//! The mdxl source carried inside the PDF.
//!
//! Every exported PDF can hold the workbook it was made from as embedded
//! files: one per Markdown part, one per picture, and a small JSON manifest
//! that says which is which. Importing such a PDF restores the workbook
//! exactly; nothing has to be guessed from the page.

use std::collections::{BTreeMap, HashMap};

use mdxl_core::Book;
use serde_json::Value;
#[cfg(any(test, feature = "export"))]
use serde_json::json;

/// Name of the manifest among the PDF's attachments.
pub(crate) const MANIFEST: &str = "mdxl/manifest.json";

/// Upper bounds for what an import accepts from a manifest.
const MAX_FILES: usize = 10_000;
const MAX_TOTAL: usize = 512 << 20;

#[cfg(any(test, feature = "export"))]
pub(crate) struct SourceFile {
    /// Attachment name, also the virtual path Typst reads it from.
    pub path: String,
    pub mime: &'static str,
    pub description: String,
    pub bytes: Vec<u8>,
}

#[cfg(any(test, feature = "export"))]
fn extension(name: &str, fallback: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e)
        .filter(|e| !e.is_empty() && e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_else(|| fallback.to_string())
}

#[cfg(any(test, feature = "export"))]
fn mime_of(path: &str) -> &'static str {
    match mdxl_core::assets::mime(path) {
        "application/octet-stream" => "application/octet-stream",
        other => other,
    }
}

/// The attachments for a workbook: its parts, its assets and the manifest.
///
/// Attachment names are generated (`mdxl/part-1.md`, `mdxl/asset-1.png`);
/// the manifest keeps the real names, which may hold characters a PDF file
/// name should not.
#[cfg(any(test, feature = "export"))]
pub(crate) fn source_files(book: &Book) -> Vec<SourceFile> {
    let mut files = Vec::new();
    let mut parts = Vec::new();
    for (i, (name, text)) in book.to_parts().into_iter().enumerate() {
        let path = format!("mdxl/part-{}.md", i + 1);
        parts.push(json!({ "name": name, "file": path }));
        files.push(SourceFile {
            path,
            mime: "text/markdown",
            description: format!("mdxl source: {name}"),
            bytes: text.into_bytes(),
        });
    }
    let mut assets = Vec::new();
    for (i, (key, bytes)) in book.assets.iter().enumerate() {
        let path = format!("mdxl/asset-{}.{}", i + 1, extension(key, "bin"));
        assets.push(json!({ "path": key, "file": path }));
        files.push(SourceFile {
            path,
            mime: mime_of(key),
            description: format!("mdxl asset: {key}"),
            bytes: bytes.clone(),
        });
    }
    let manifest = json!({
        "mdxl": 1,
        "generator": format!("mdxl-pdf {}", env!("CARGO_PKG_VERSION")),
        "parts": parts,
        "assets": assets,
    });
    files.insert(
        0,
        SourceFile {
            path: MANIFEST.to_string(),
            mime: "application/json",
            description: "mdxl source manifest".to_string(),
            bytes: serde_json::to_vec_pretty(&manifest).unwrap_or_default(),
        },
    );
    files
}

/// Rebuilds the workbook from a PDF's attachments. `None` when the PDF was
/// not made by mdxl (no manifest).
pub(crate) fn rebuild(attachments: &HashMap<String, Vec<u8>>) -> Option<Result<Book, String>> {
    let manifest = attachments.get(MANIFEST)?;
    Some(rebuild_from(manifest, attachments))
}

fn rebuild_from(manifest: &[u8], attachments: &HashMap<String, Vec<u8>>) -> Result<Book, String> {
    let manifest: Value = serde_json::from_slice(manifest)
        .map_err(|e| format!("the embedded mdxl manifest is not valid JSON: {e}"))?;
    let version = manifest.get("mdxl").and_then(Value::as_u64).unwrap_or(0);
    if version != 1 {
        return Err(format!(
            "the embedded mdxl source has format version {version}, which this version cannot read"
        ));
    }
    let list = |key: &str| -> Vec<Value> {
        manifest
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let (part_list, asset_list) = (list("parts"), list("assets"));
    if part_list.is_empty() {
        return Err("the embedded mdxl manifest lists no document".into());
    }
    if part_list.len() + asset_list.len() > MAX_FILES {
        return Err("the embedded mdxl manifest lists too many files".into());
    }
    let mut total = 0usize;
    let mut fetch = |entry: &Value| -> Result<Vec<u8>, String> {
        let file = entry
            .get("file")
            .and_then(Value::as_str)
            .ok_or("the embedded mdxl manifest has an entry without a file")?;
        let bytes = attachments
            .get(file)
            .ok_or_else(|| format!("the PDF lacks the attachment '{file}' its manifest lists"))?;
        total = total.saturating_add(bytes.len());
        if total > MAX_TOTAL {
            return Err("the embedded mdxl source is too large".into());
        }
        Ok(bytes.clone())
    };

    let mut parts: Vec<(String, String)> = Vec::new();
    for (i, entry) in part_list.iter().enumerate() {
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("{}.md", i + 1));
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains(['/', '\\', ':'])
            || !name.to_ascii_lowercase().ends_with(".md")
            || parts.iter().any(|(n, _)| n == &name)
        {
            return Err("unsafe or duplicate embedded Markdown part name".into());
        }
        let text = String::from_utf8(fetch(entry)?)
            .map_err(|_| format!("the embedded part '{name}' is not UTF-8"))?;
        parts.push((name, text));
    }
    let mut assets = BTreeMap::new();
    for entry in &asset_list {
        let Some(path) = entry.get("path").and_then(Value::as_str) else {
            continue;
        };
        // Only relative paths inside the document's folder are honoured.
        let safe = !path.contains([':', '\\'])
            && path
                .split('/')
                .all(|part| !part.is_empty() && !part.starts_with('.'))
            && (path.starts_with("image/") || mdxl_core::assets::mime(path).starts_with("image/"));
        if safe {
            assets.insert(path.to_string(), fetch(entry)?);
        }
    }
    let mut book = Book::from_parts(&parts)?;
    book.assets = assets;
    Ok(book)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attachments(book: &Book) -> HashMap<String, Vec<u8>> {
        source_files(book)
            .into_iter()
            .map(|f| (f.path, f.bytes))
            .collect()
    }

    #[test]
    fn files_round_trip_without_a_pdf() {
        let mut book = Book::from_parts(&[
            (
                "1.md".to_string(),
                "# 売上\n\n| a | b |\n|---|---|\n| 1 | `=A2*2` |\n".to_string(),
            ),
            ("2.md".to_string(), "後半\n".to_string()),
        ])
        .unwrap();
        book.assets
            .insert("image/ロゴ 1.png".to_string(), vec![1, 2, 3]);
        let files = source_files(&book);
        assert_eq!(files[0].path, MANIFEST);
        assert_eq!(files[1].path, "mdxl/part-1.md");
        assert_eq!(files[3].path, "mdxl/asset-1.png");
        assert_eq!(files[3].mime, "image/png");

        let again = rebuild(&attachments(&book)).unwrap().unwrap();
        assert_eq!(again.to_parts(), book.to_parts());
        assert_eq!(again.assets, book.assets);
    }

    #[test]
    fn no_manifest_means_not_an_mdxl_pdf() {
        assert!(rebuild(&HashMap::new()).is_none());
    }

    #[test]
    fn damaged_manifests_are_errors_not_panics() {
        let book = Book::from_markdown("| a |\n|---|\n| 1 |\n").unwrap();
        let mut a = attachments(&book);
        a.remove("mdxl/part-1.md");
        assert!(rebuild(&a).unwrap().is_err());
        for bad in [
            "",
            "[]",
            "{\"mdxl\": 2}",
            "{\"mdxl\": 1}",
            "{\"mdxl\": 1, \"parts\": [{}]}",
            "{\"mdxl\": 1, \"parts\": [{\"file\": 3}]}",
        ] {
            let mut a = attachments(&book);
            a.insert(MANIFEST.to_string(), bad.as_bytes().to_vec());
            assert!(rebuild(&a).unwrap().is_err(), "{bad}");
        }
    }

    #[test]
    fn asset_paths_cannot_escape_the_document() {
        let book = Book::from_markdown("| a |\n|---|\n| 1 |\n").unwrap();
        let mut a = attachments(&book);
        a.insert("x".to_string(), vec![9]);
        a.insert(
            MANIFEST.to_string(),
            br#"{"mdxl":1,"parts":[{"name":"1.md","file":"mdxl/part-1.md"}],
                "assets":[{"path":"../evil.png","file":"x"},{"path":"/abs.png","file":"x"},
                          {"path":"c:\\x.png","file":"x"},{"path":"image/ok.png","file":"x"}]}"#
                .to_vec(),
        );
        let book = rebuild(&a).unwrap().unwrap();
        assert_eq!(book.assets.keys().collect::<Vec<_>>(), vec!["image/ok.png"]);
    }
}
