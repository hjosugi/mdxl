//! Excel (xlsx) import and export for mdxl.
//!
//! The aim is layout fidelity: a workbook that is imported and exported
//! again should look the same in Excel, down to the things grid-paper forms
//! are made of (narrow equal columns, merged ranges, hair and dotted borders,
//! vertical text, print area and fit-to-page).
//!
//! ```
//! use mdxl_core::Book;
//!
//! let book = Book::from_markdown("| a | b |\n|---|---|\n| 2 | `=A2*21` |\n").unwrap();
//! let bytes = mdxl_xlsx::export_xlsx(&book).unwrap();
//! let again = mdxl_xlsx::import_xlsx(&bytes).unwrap();
//! assert_eq!(again.value(0, 2, 2), mdxl_core::Value::Number(42.0));
//! ```

mod color;
mod export;
mod features;
mod import;
mod marker;
mod notes;
mod numfmt;
mod peek;
mod pkg;
pub mod units;
mod xml;

use mdxl_core::Book;

/// Starts the line in a picture's alt text after which the source of the
/// Mermaid diagram the picture shows follows.
pub const MERMAID_MARKER: &str = "mdxl:mermaid";
/// Starts the line in a picture's alt text after which the SVG the picture
/// was rendered from follows.
pub const SVG_MARKER: &str = "mdxl:svg";

/// Reads an xlsx workbook.
pub fn import_xlsx(bytes: &[u8]) -> Result<Book, String> {
    import_xlsx_with_report(bytes).map(|r| r.0)
}

/// Reads an xlsx workbook and reports, in plain sentences, what could not be
/// carried over.
pub fn import_xlsx_with_report(bytes: &[u8]) -> Result<(Book, Vec<String>), String> {
    import::import(bytes)
}

/// Writes a workbook as xlsx.
pub fn export_xlsx(book: &Book) -> Result<Vec<u8>, String> {
    export_xlsx_with_report(book).map(|r| r.0)
}

/// Writes a workbook as xlsx and reports what Excel cannot hold.
pub fn export_xlsx_with_report(book: &Book) -> Result<(Vec<u8>, Vec<String>), String> {
    export::export(book)
}
