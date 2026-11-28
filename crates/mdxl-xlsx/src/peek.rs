//! The few facts about a [`Book`] that mdxl-core has no reader for yet.
//!
//! Everything here looks at the engine's records only to learn *where*
//! things are (which rows and columns have records, which cells exist) and
//! at settings the core keeps nowhere else. What a cell looks like always
//! comes from the core's readers.

use ironcalc_base::types::{Cell, SheetState};
use mdxl_core::Book;

/// Rows that have a record (a height, a hidden flag or a format).
pub fn rows(book: &Book, si: u32) -> Vec<i32> {
    let mut out: Vec<i32> = sheet(book, si)
        .map(|w| w.rows.iter().map(|r| r.r).collect())
        .unwrap_or_default();
    out.sort_unstable();
    out.dedup();
    out
}

/// Column ranges that have a record: `(first, last)`.
pub fn col_ranges(book: &Book, si: u32) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = sheet(book, si)
        .map(|w| w.cols.iter().map(|c| (c.min, c.max)).collect())
        .unwrap_or_default();
    out.sort_unstable();
    out
}

/// The stored width of a column in pixels even when it is hidden.
pub fn stored_col_width(book: &Book, si: u32, col: i32) -> Option<f64> {
    sheet(book, si)?
        .cols
        .iter()
        .find(|c| col >= c.min && col <= c.max && c.custom_width)
        .map(|c| c.width * ironcalc_base::COLUMN_WIDTH_FACTOR)
}

/// The stored height of a row in pixels even when it is hidden.
pub fn stored_row_height(book: &Book, si: u32, row: i32) -> Option<f64> {
    sheet(book, si)?
        .rows
        .iter()
        .find(|r| r.r == row && r.custom_height)
        .map(|r| r.height * ironcalc_base::ROW_HEIGHT_FACTOR)
}

/// Rows whose format applies to every cell without one of its own.
pub fn formatted_rows(book: &Book, si: u32) -> Vec<i32> {
    let mut out: Vec<i32> = sheet(book, si)
        .map(|w| {
            w.rows
                .iter()
                .filter(|r| r.custom_format)
                .map(|r| r.r)
                .collect()
        })
        .unwrap_or_default();
    out.sort_unstable();
    out
}

/// Column ranges whose format applies to every cell without one of its own.
pub fn formatted_cols(book: &Book, si: u32) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = sheet(book, si)
        .map(|w| {
            w.cols
                .iter()
                .filter(|c| c.style.is_some())
                .map(|c| (c.min, c.max))
                .collect()
        })
        .unwrap_or_default();
    out.sort_unstable();
    out
}

/// Every cell that has a record, in row order. Cells filled by a spilling
/// formula are left out: they are results, not content.
pub fn cells(book: &Book, si: u32) -> Vec<(i32, i32)> {
    let mut out: Vec<(i32, i32)> = sheet(book, si)
        .map(|w| {
            w.sheet_data
                .cells()
                .filter(|(_, _, cell)| !matches!(cell.as_ref(), Cell::SpillCell { .. }))
                .map(|(r, c, _)| (r, c))
                .collect()
        })
        .unwrap_or_default();
    out.sort_unstable();
    out
}

pub fn tab_color(book: &Book, si: u32) -> Option<String> {
    let w = sheet(book, si)?;
    mdxl_core::style::normalize_color(&w.color.to_rgb(&book.model().workbook.theme))
}

pub fn very_hidden(book: &Book, si: u32) -> bool {
    sheet(book, si).is_some_and(|w| w.state == SheetState::VeryHidden)
}

/// Workbook-level names: `(name, formula without the leading "=")`.
pub fn names(book: &Book) -> Vec<(String, String)> {
    book.model()
        .get_defined_name_list()
        .into_iter()
        .filter(|(_, scope, _)| scope.is_none())
        .map(|(name, _, formula)| (name, formula.trim_start_matches('=').to_string()))
        .collect()
}

fn sheet(book: &Book, si: u32) -> Option<&ironcalc_base::types::Worksheet> {
    book.model().workbook.worksheets.get(si as usize)
}
