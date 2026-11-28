//! PDF export and import for mdxl.
//!
//! # Export
//!
//! [`export_pdf`] typesets a workbook with [Typst](https://typst.app) used as
//! a library. Prose flows the way a Markdown document should; sheets are not
//! handed to Typst's table layout but drawn piece by piece at coordinates
//! computed here, so that what Excel controls when it prints is controlled
//! here too: where pages break, which rows repeat, how a border is shared
//! between two cells, how far text runs into its empty neighbours, what
//! happens to a merged cell cut by a page boundary.
//!
//! How a sheet joins the surrounding text is described in the documentation
//! of [`PdfOptions`].
//!
//! # Import
//!
//! [`import_pdf`] first looks for the mdxl source the exporter attaches to
//! its PDFs and, when present, restores exactly that workbook. Any other PDF
//! is reconstructed page by page: ruling lines become a grid of cells with
//! borders, text goes into the cells it sits in, and a page without rulings
//! is split into rows and columns by its white space.

mod embed;
#[cfg(feature = "export")]
mod export;
#[cfg(feature = "export")]
mod fonts;
#[cfg(feature = "export")]
mod header;
mod import;
pub use import::import_pdf;
#[cfg(feature = "export")]
mod markdown;
#[cfg(feature = "export")]
mod paginate;
#[cfg(feature = "export")]
mod shared;
#[cfg(feature = "export")]
mod sheet;
#[cfg(feature = "export")]
mod typ;
#[cfg(feature = "export")]
mod world;

#[cfg(feature = "export")]
use std::path::PathBuf;

#[cfg(feature = "export")]
use mdxl_core::Book;

#[cfg(feature = "export")]
pub use world::Moment;

/// Settings for [`export_pdf`].
///
/// # Sheets and the text around them
///
/// A sheet **owns its pages** when it has page settings of its own (paper,
/// orientation, margins, header or footer), is fitted to a number of pages
/// down (`scale: fit-page`, `fit 1x2` ...), is centred vertically, or stands
/// alone between page breaks, which is the shape every converted Excel
/// workbook has. It then starts on a fresh page and is printed as Excel
/// prints a sheet, the heading that merely names it becomes a PDF bookmark
/// instead of printed text, and the text after it resumes on a new page.
///
/// Every other sheet is **inline**: it starts where the text is. One that
/// fits on a page is kept in one piece; a longer one fills the rest of the
/// page and continues on the following pages.
#[derive(Clone, Debug)]
#[cfg(feature = "export")]
pub struct PdfOptions {
    /// Attach the mdxl source (Markdown and pictures) to the PDF, so that
    /// [`import_pdf`] gets the same workbook back.
    pub embed_source: bool,
    /// Print the heading that names a sheet even where the sheet would own
    /// its pages; a sheet alone between page breaks is then laid out inline.
    pub sheet_headings: bool,
    /// Extra folders to look for fonts in, besides the system's.
    pub font_dirs: Vec<PathBuf>,
    /// Extra fonts as file contents (TrueType/OpenType, collections included).
    pub fonts: Vec<Vec<u8>>,
    /// The moment shown by `&D` / `&T` and stored as the creation date;
    /// the current local time when `None`.
    pub now: Option<Moment>,
    /// Write the generated Typst source here, for debugging.
    #[doc(hidden)]
    pub debug_source: Option<PathBuf>,
}

#[cfg(feature = "export")]
impl Default for PdfOptions {
    fn default() -> Self {
        PdfOptions {
            embed_source: true,
            sheet_headings: false,
            font_dirs: Vec::new(),
            fonts: Vec::new(),
            now: None,
            debug_source: None,
        }
    }
}

/// A finished export.
#[derive(Clone, Debug)]
#[cfg(feature = "export")]
pub struct PdfExport {
    pub pdf: Vec<u8>,
    /// Things worth telling the user: substituted fonts, pictures that
    /// could not be shown.
    pub notes: Vec<String>,
    /// Number of pages.
    pub pages: usize,
}

/// Writes a workbook as PDF.
#[cfg(feature = "export")]
pub fn export_pdf(book: &Book, options: &PdfOptions) -> Result<Vec<u8>, String> {
    export_pdf_with_notes(book, options).map(|e| e.pdf)
}

/// Writes a workbook as PDF and reports what could not be done faithfully.
#[cfg(feature = "export")]
pub fn export_pdf_with_notes(book: &Book, options: &PdfOptions) -> Result<PdfExport, String> {
    export::export(book, options)
}

/// Compiles Typst source with the exporter's fonts. For experiments and tests.
#[doc(hidden)]
#[cfg(feature = "export")]
pub fn compile_typst(source: &str, files: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let fonts = fonts::FontSet::new(&[], &[]);
    let files: Vec<(String, std::sync::Arc<Vec<u8>>)> = files
        .iter()
        .map(|(p, b)| (p.clone(), std::sync::Arc::new(b.clone())))
        .collect();
    let world = world::MdxlWorld::new(fonts.data(), source.to_string(), &files, Moment::now())?;
    world.pdf(None)
}
