//! The environment Typst compiles in: one generated source file, the fonts,
//! and the images and attachments as virtual files.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use typst::diag::{FileError, FileResult, Severity, SourceDiagnostic};
use typst::foundations::{Bytes, Datetime, Duration};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World, WorldExt};
use typst_layout::PagedDocument;

use crate::fonts::FontData;

/// A wall-clock moment, for `&D` / `&T` and the PDF's creation date.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Moment {
    /// The local time now.
    pub fn now() -> Moment {
        use chrono::{Datelike, Timelike};
        let t = chrono::Local::now();
        Moment {
            year: t.year(),
            month: t.month() as u8,
            day: t.day() as u8,
            hour: t.hour() as u8,
            minute: t.minute() as u8,
            second: t.second() as u8,
        }
    }
}

fn library() -> &'static LazyHash<Library> {
    static LIB: OnceLock<LazyHash<Library>> = OnceLock::new();
    LIB.get_or_init(|| LazyHash::new(Library::default()))
}

fn file_id(path: &str) -> Option<FileId> {
    Some(RootedPath::new(VirtualRoot::Project, VirtualPath::new(path).ok()?).intern())
}

pub(crate) struct MdxlWorld {
    fonts: Arc<FontData>,
    main: Source,
    files: HashMap<FileId, Bytes>,
    now: Moment,
}

impl MdxlWorld {
    /// `files` are `(virtual path, bytes)`; paths are relative to the project root.
    pub fn new(
        fonts: Arc<FontData>,
        source: String,
        files: &[(String, Arc<Vec<u8>>)],
        now: Moment,
    ) -> Result<MdxlWorld, String> {
        let main_id = file_id("main.typ").ok_or("internal: bad main path")?;
        let mut map = HashMap::new();
        for (path, bytes) in files {
            let id = file_id(path).ok_or_else(|| format!("internal: bad file path {path:?}"))?;
            map.insert(id, Bytes::new(ArcBytes(bytes.clone())));
        }
        Ok(MdxlWorld {
            fonts,
            main: Source::new(main_id, source),
            files: map,
            now,
        })
    }

    /// Lays the document out. On failure returns, per diagnostic, the
    /// message and the generated source line it points at.
    pub fn compile(&self) -> Result<PagedDocument, Vec<(String, String)>> {
        let result = typst::compile::<PagedDocument>(self);
        result
            .output
            .map_err(|errors| errors.iter().map(|e| self.describe(e)).collect())
    }

    /// Lays the document out and writes it as PDF.
    pub fn pdf(&self, title: Option<&str>) -> Result<Vec<u8>, String> {
        let document = self.compile().map_err(|d| {
            let text: Vec<String> = d
                .iter()
                .take(5)
                .map(|(m, l)| format!("{m} [{l}]"))
                .collect();
            format!("typesetting failed: {}", text.join("; "))
        })?;
        self.export(&document, title)
    }

    pub fn export(&self, document: &PagedDocument, title: Option<&str>) -> Result<Vec<u8>, String> {
        use typst::foundations::Smart;
        let stamp = Datetime::from_ymd_hms(
            self.now.year,
            self.now.month,
            self.now.day,
            self.now.hour,
            self.now.minute,
            self.now.second,
        )
        .map(typst_pdf::Timestamp::new_utc);
        let options = typst_pdf::PdfOptions {
            // Stable across exports of the same document, which keeps the
            // PDF's identifier steady for viewers that remember positions.
            ident: match title {
                Some(t) => Smart::Custom(format!("mdxl:{t}")),
                None => Smart::Auto,
            },
            creator: Smart::Custom(Some(format!("mdxl {}", env!("CARGO_PKG_VERSION")))),
            timestamp: stamp,
            // Thousands of absolutely placed boxes make a poor tag tree and a
            // much larger file; the text stays selectable without it.
            tagged: false,
            ..typst_pdf::PdfOptions::default()
        };
        typst_pdf::pdf(document, &options).map_err(|errors| {
            let out: Vec<String> = errors.iter().take(5).map(|e| self.describe(e).0).collect();
            format!("writing the PDF failed: {}", out.join("; "))
        })
    }

    /// A diagnostic as `(message with hints, the source line it concerns)`.
    fn describe(&self, d: &SourceDiagnostic) -> (String, String) {
        let mut text = d.message.to_string();
        if d.severity == Severity::Warning {
            text = format!("warning: {text}");
        }
        for h in &d.hints {
            text.push_str(&format!(" (hint: {})", h.v));
        }
        let mut line = String::new();
        if let Some(range) = self.range(d.span) {
            let src = self.main.text();
            let at = range.start.min(src.len());
            let start = src[..at].rfind('\n').map_or(0, |i| i + 1);
            let end = src[at..].find('\n').map_or(src.len(), |i| at + i);
            line = src[start..end].to_string();
        }
        (text, line)
    }
}

/// Shares one allocation between the workbook's assets and Typst.
struct ArcBytes(Arc<Vec<u8>>);

impl AsRef<[u8]> for ArcBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl World for MdxlWorld {
    fn library(&self) -> &LazyHash<Library> {
        library()
    }

    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.book()
    }

    fn main(&self) -> FileId {
        self.main.id()
    }

    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main.id() {
            Ok(self.main.clone())
        } else {
            Err(FileError::NotSource)
        }
    }

    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.main.id() {
            return Ok(Bytes::from_string(self.main.text().to_string()));
        }
        self.files
            .get(&id)
            .cloned()
            .ok_or_else(|| FileError::NotFound(id.get().vpath().get_without_slash().into()))
    }

    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }

    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        Datetime::from_ymd(self.now.year, self.now.month, self.now.day)
    }
}
