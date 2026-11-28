//! Opening, saving, exporting and printing.
//!
//! The same file `<input>` serves the web and the desktop builds (the desktop
//! webview shows a native dialog for it). Saving writes to disk on desktop and
//! downloads on the web.

use dioxus::prelude::*;
use mdxl_core::Book;

use crate::state::{App, FileInfo};

/// Opens the file picker (the hidden input in the root component).
pub fn open() {
    crate::js::run(
        "const f = document.getElementById('mdxl-file'); if (f) { f.value = ''; f.click(); }",
    );
}

pub fn pick_image() {
    crate::js::run(
        "const f = document.getElementById('mdxl-image'); if (f) { f.value = ''; f.click(); }",
    );
}

fn ext(name: &str) -> String {
    name.rsplit('.').next().unwrap_or("").to_ascii_lowercase()
}

fn stem(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s.to_string(),
        _ => name.to_string(),
    }
}

fn is_image(name: &str) -> bool {
    matches!(
        ext(name).as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp"
    )
}

/// Builds a workbook from dropped or picked files: one Markdown file, several
/// numbered ones (`1.md`, `2.md`, ...), an Excel file or a PDF, plus pictures.
pub fn book_from_files(files: Vec<(String, Vec<u8>)>) -> Result<(Book, String), String> {
    let mut md: Vec<(String, String)> = Vec::new();
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    let mut other: Option<(String, Vec<u8>)> = None;
    for (name, bytes) in files {
        let base = name.rsplit(['/', '\\']).next().unwrap_or(&name).to_string();
        match ext(&base).as_str() {
            "md" | "markdown" | "txt" => {
                let text = String::from_utf8(bytes)
                    .map_err(|_| format!("{base} は UTF-8 のテキストではありません"))?;
                md.push((base, text));
            }
            "xlsx" | "xlsm" | "pdf" => other = Some((base, bytes)),
            _ if is_image(&base) => images.push((base, bytes)),
            _ => {
                return Err(format!(
                    "{base} は開けない形式です（.md / .xlsx / .pdf / 画像）"
                ));
            }
        }
    }
    let (mut book, name) = if let Some((name, bytes)) = other {
        match ext(&name).as_str() {
            "pdf" => (import_pdf(&bytes)?, format!("{}.md", stem(&name))),
            _ => (import_xlsx(&bytes)?, format!("{}.md", stem(&name))),
        }
    } else if md.len() > 1 {
        // A split document: order by the number in the file name.
        md.sort_by_key(|(n, _)| stem(n).parse::<u64>().unwrap_or(u64::MAX));
        (Book::from_parts(&md)?, "文書".to_string())
    } else if let Some((name, text)) = md.pop() {
        (Book::from_markdown(&text)?, name)
    } else if !images.is_empty() {
        // Pictures alone go into the current document instead.
        return Err("画像は「挿入 → 画像」から追加してください".into());
    } else {
        return Err("開くファイルがありません".into());
    };
    for (name, bytes) in images {
        let path = format!("image/{name}");
        book.assets.insert(path, bytes);
    }
    Ok((book, name))
}

#[cfg(feature = "xlsx")]
fn import_xlsx(bytes: &[u8]) -> Result<Book, String> {
    mdxl_xlsx::import_xlsx(bytes)
}

#[cfg(not(feature = "xlsx"))]
fn import_xlsx(_bytes: &[u8]) -> Result<Book, String> {
    Err("この版は Excel の読み込みに対応していません".into())
}

#[cfg(feature = "pdf-read")]
fn import_pdf(bytes: &[u8]) -> Result<Book, String> {
    mdxl_pdf::import_pdf(bytes)
}

#[cfg(not(feature = "pdf-read"))]
fn import_pdf(_bytes: &[u8]) -> Result<Book, String> {
    Err("この版は PDF の読み込みに対応していません".into())
}

/// Reads the files from a file input or drop event and opens them.
pub fn open_files(app: App, files: Vec<dioxus::html::FileData>) {
    spawn(async move {
        let mut loaded = Vec::new();
        #[allow(unused_mut)]
        let mut path = None;
        for f in files {
            let name = f.name();
            #[cfg(not(target_arch = "wasm32"))]
            {
                let p = f.path();
                if !p.as_os_str().is_empty() && ext(&name) == "md" {
                    path = Some(p);
                }
            }
            match f.read_bytes().await {
                Ok(bytes) => loaded.push((name, bytes.to_vec())),
                Err(e) => {
                    let mut status = app.status;
                    status.set(format!("{name} を読めませんでした: {e}"));
                    return;
                }
            }
        }
        let single_md = loaded.len() == 1 && ext(&loaded[0].0) == "md";
        match book_from_files(loaded) {
            Ok((book, name)) => {
                #[cfg(not(target_arch = "wasm32"))]
                let book = match (&path, single_md) {
                    // Reopen from disk so pictures next to the file come along.
                    (Some(p), true) => Book::open(p).unwrap_or(book),
                    _ => book,
                };
                let _ = single_md;
                app.load(
                    book,
                    FileInfo {
                        name,
                        path: if single_md { path } else { None },
                    },
                );
            }
            Err(e) => {
                let mut status = app.status;
                status.set(e);
            }
        }
    });
}

/// Adds picked pictures to the active sheet at the active cell.
pub fn insert_images(app: App, files: Vec<dioxus::html::FileData>) {
    spawn(async move {
        for f in files {
            let name = f.name();
            let Ok(bytes) = f.read_bytes().await else {
                continue;
            };
            let bytes = bytes.to_vec();
            let si = app.si();
            let at = app.sel.peek().anchor;
            let mut book = app.book;
            let path = {
                let b = book.peek();
                mdxl_core::assets::unique_image_path(&|p| b.assets.contains_key(p), &name)
            };
            let size = mdxl_core::assets::image_size(&bytes).map(|(w, h)| {
                let k = (480.0 / w).min(360.0 / h).min(1.0);
                ((w * k).round(), (h * k).round())
            });
            book.write().assets.insert(path.clone(), bytes);
            let kind = mdxl_core::ObjectKind::Image {
                alt: stem(&name),
                src: path,
                title: None,
            };
            app.change(|b| b.add_object(si, kind, at, size).map(|_| ()));
        }
    });
}

/// Hands a file to the user: a save dialog on desktop, a download on the web.
pub fn deliver(app: App, name: String, mime: &'static str, bytes: Vec<u8>) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = mime;
        spawn(async move {
            let picked = rfd::AsyncFileDialog::new()
                .set_file_name(&name)
                .save_file()
                .await;
            let mut status = app.status;
            if let Some(handle) = picked {
                let path = handle.path().to_path_buf();
                match std::fs::write(&path, &bytes) {
                    Ok(()) => status.set(format!("{} に書き出しました", path.display())),
                    Err(e) => status.set(format!("書き出せませんでした: {e}")),
                }
            }
        });
    }
    #[cfg(target_arch = "wasm32")]
    {
        crate::js::download(&name, mime, &bytes);
        let mut status = app.status;
        status.set(format!("{name} をダウンロードしました"));
    }
}

/// A zip with the Markdown file(s) and the `image/` folder.
pub fn package(book: &Book, base: &str) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let parts = book.to_parts();
        if parts.len() > 1 {
            for (name, text) in &parts {
                zip.start_file(format!("{base}/{name}"), opts)
                    .map_err(|e| e.to_string())?;
                zip.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            }
        } else {
            zip.start_file(format!("{base}.md"), opts)
                .map_err(|e| e.to_string())?;
            zip.write_all(book.to_markdown().as_bytes())
                .map_err(|e| e.to_string())?;
        }
        let prefix = if parts.len() > 1 {
            format!("{base}/")
        } else {
            String::new()
        };
        for (path, bytes) in &book.assets {
            zip.start_file(format!("{prefix}{path}"), opts)
                .map_err(|e| e.to_string())?;
            zip.write_all(bytes).map_err(|e| e.to_string())?;
        }
        zip.finish().map_err(|e| e.to_string())?;
    }
    Ok(buf.into_inner())
}

/// Saves the document. `as_new` always asks where.
pub fn save(app: App, as_new: bool) {
    if *app.view.peek() == crate::state::View::Markdown {
        app.apply_markdown();
    }
    if app.editing.peek().is_some() {
        app.commit_edit(0, 0);
    }
    let file = app.file.peek().clone();
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut app = app;
        if let (Some(path), false) = (file.path.clone(), as_new) {
            match app.book.peek().save(&path) {
                Ok(()) => {
                    app.dirty.set(false);
                    app.status.set(format!("{} に保存しました", path.display()));
                }
                Err(e) => app.status.set(e),
            }
            return;
        }
        spawn(async move {
            let picked = rfd::AsyncFileDialog::new()
                .add_filter("Markdown", &["md"])
                .set_file_name(&file.name)
                .save_file()
                .await;
            if let Some(handle) = picked {
                let mut path = handle.path().to_path_buf();
                if path.extension().is_none() {
                    path.set_extension("md");
                }
                match app.book.peek().save(&path) {
                    Ok(()) => {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("文書.md")
                            .to_string();
                        app.file.set(FileInfo {
                            name,
                            path: Some(path.clone()),
                        });
                        app.dirty.set(false);
                        app.status.set(format!("{} に保存しました", path.display()));
                    }
                    Err(e) => app.status.set(e),
                }
            }
        });
    }
    #[cfg(target_arch = "wasm32")]
    {
        let _ = as_new;
        let mut app = app;
        let book = app.book.peek();
        let base = stem(&file.name);
        if book.assets.is_empty() && book.doc().parts.len() == 1 {
            let text = book.to_markdown();
            drop(book);
            deliver(
                app,
                format!("{base}.md"),
                "text/markdown",
                text.into_bytes(),
            );
        } else {
            match package(&book, &base) {
                Ok(bytes) => {
                    drop(book);
                    deliver(app, format!("{base}.zip"), "application/zip", bytes);
                }
                Err(e) => {
                    drop(book);
                    app.status.set(e);
                }
            }
        }
        app.dirty.set(false);
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Export {
    Xlsx,
    Pdf,
    StandardMarkdown,
    CompactMarkdown,
    Html,
    Package,
}

pub fn export(app: App, kind: Export) {
    if *app.view.peek() == crate::state::View::Markdown {
        app.apply_markdown();
    }
    let base = stem(&app.file.peek().name);
    let book = app.book.peek();
    let result: Result<(String, &'static str, Vec<u8>), String> = match kind {
        Export::StandardMarkdown => Ok((
            format!("{base}.standard.md"),
            "text/markdown",
            mdxl_core::stdmd::to_standard_markdown(&book).into_bytes(),
        )),
        Export::CompactMarkdown => Ok((
            format!("{base}.compact.md"),
            "text/markdown",
            mdxl_core::stdmd::to_compact_markdown(&book).into_bytes(),
        )),
        Export::Html => {
            let html =
                mdxl_core::html::document_html(&book, &mdxl_core::html::HtmlOptions::default());
            Ok((format!("{base}.html"), "text/html", html.into_bytes()))
        }
        Export::Package => {
            package(&book, &base).map(|b| (format!("{base}.zip"), "application/zip", b))
        }
        Export::Xlsx => export_xlsx(&book).map(|b| {
            (
                format!("{base}.xlsx"),
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                b,
            )
        }),
        Export::Pdf => export_pdf(&book).map(|b| (format!("{base}.pdf"), "application/pdf", b)),
    };
    drop(book);
    match result {
        Ok((name, mime, bytes)) => deliver(app, name, mime, bytes),
        Err(e) if kind == Export::Pdf => {
            // Without the PDF engine, the browser's print dialog can save a PDF.
            let mut status = app.status;
            status.set(format!("{e}。印刷ダイアログから PDF に保存できます"));
            print(app);
        }
        Err(e) => {
            let mut status = app.status;
            status.set(e);
        }
    }
}

#[cfg(feature = "xlsx")]
fn export_xlsx(book: &Book) -> Result<Vec<u8>, String> {
    mdxl_xlsx::export_xlsx(book)
}

#[cfg(not(feature = "xlsx"))]
fn export_xlsx(_book: &Book) -> Result<Vec<u8>, String> {
    Err("この版は Excel への書き出しに対応していません".into())
}

#[cfg(feature = "pdf")]
fn export_pdf(book: &Book) -> Result<Vec<u8>, String> {
    mdxl_pdf::export_pdf(book, &mdxl_pdf::PdfOptions::default())
}

#[cfg(not(feature = "pdf"))]
fn export_pdf(_book: &Book) -> Result<Vec<u8>, String> {
    Err("この版は PDF の直接書き出しに対応していません".into())
}

/// Prints through the platform's print dialog.
pub fn print(app: App) {
    if *app.view.peek() == crate::state::View::Markdown {
        app.apply_markdown();
    }
    let html =
        mdxl_core::html::document_html(&app.book.peek(), &mdxl_core::html::HtmlOptions::default());
    crate::js::print_html(&html);
}

/// A fresh, empty workbook.
pub fn new_document(app: App) {
    let mut book = Book::new();
    let _ = book.set_cell(0, 1, 1, "");
    app.load(
        book,
        FileInfo {
            name: "無題.md".into(),
            path: None,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_split_documents_in_number_order() {
        let files = vec![
            ("10.md".to_string(), b"| c |\n|---|\n| 3 |\n".to_vec()),
            ("2.md".to_string(), b"| b |\n|---|\n| 2 |\n".to_vec()),
            (
                "1.md".to_string(),
                b"| a |\n|---|\n| `=Sheet2!A2+Sheet3!A2` |\n".to_vec(),
            ),
            ("logo.png".to_string(), vec![1, 2, 3]),
        ];
        let (book, _) = book_from_files(files).unwrap();
        assert_eq!(book.value(0, 2, 1), mdxl_core::Value::Number(5.0));
        assert_eq!(book.doc().parts.len(), 3);
        assert!(book.assets.contains_key("image/logo.png"));
        assert!(book_from_files(vec![("x.exe".into(), vec![])]).is_err());
    }

    #[test]
    fn package_contains_markdown_and_images() {
        let mut book = Book::from_markdown("| a |\n|---|\n| 1 |\n\n![p](image/p.png)\n").unwrap();
        book.assets.insert("image/p.png".into(), vec![9, 9]);
        let zip = package(&book, "doc").unwrap();
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        let names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().unwrap().to_string())
            .collect();
        assert_eq!(names, vec!["doc.md", "image/p.png"]);
    }
}
