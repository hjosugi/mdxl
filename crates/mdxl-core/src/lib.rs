//! mdxl-core: a spreadsheet whose file format is Markdown.
//!
//! A workbook is one Markdown file (or a directory of `1.md`, `2.md`, ...).
//! Every GFM table in it is a sheet: cells may hold formulas, and a trailing
//! `<!-- mdxl ... -->` comment carries what Markdown itself cannot express
//! (column widths, merges, borders, number formats, page setup). Diagrams and
//! charts are Mermaid code blocks; pictures live under `image/`.
//!
//! ```
//! use mdxl_core::{Book, Value};
//!
//! let book = Book::from_markdown("| a | b |\n|---|---|\n| 2 | `=A2*21` |\n").unwrap();
//! assert_eq!(book.value(0, 2, 2), Value::Number(42.0));
//! ```

pub mod assets;
pub mod book;
pub mod cell;
mod compact;
pub mod doc;
pub mod draw;
pub mod edit;
pub mod features;
#[cfg(not(target_arch = "wasm32"))]
pub mod fs;
pub mod html;
mod japanese;
pub mod layout;
pub mod load;
pub mod mermaid;
pub mod page;
pub mod props;
pub mod refs;
pub mod save;
pub mod scan;
pub mod spec;
pub mod stdmd;
pub mod style;
mod tblfm;

pub use book::{Book, Value};
pub use cell::Input;
pub use doc::{Block, Doc, Object, ObjectKind, Part, SheetMeta};
pub use page::{PageSetup, Paper, Scale};
pub use refs::Rect;
pub use style::{CellStyle, Decl, Edge, HAlign, Line, VAlign};

impl Book {
    /// Reads a workbook from Markdown.
    pub fn from_markdown(text: &str) -> Result<Book, String> {
        load::from_markdown(text)
    }

    /// Reads a workbook from several files, in order.
    pub fn from_parts(files: &[(String, String)]) -> Result<Book, String> {
        load::from_parts(files)
    }
}
