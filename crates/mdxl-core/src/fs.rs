//! Reading and writing documents on disk.
//!
//! A document is either one `.md` file or a directory holding `1.md`, `2.md`,
//! ... (each file starts on a new page). Pictures sit in `image/` beside it.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::book::Book;
use crate::doc::{Block, ObjectKind, Part};

fn io<T>(r: std::io::Result<T>, what: &str, path: &Path) -> Result<T, String> {
    r.map_err(|e| format!("{what} {}: {e}", path.display()))
}

/// The numbered files of a directory document, in order.
pub fn part_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut numbered: Vec<(u64, PathBuf)> = Vec::new();
    for entry in io(fs::read_dir(dir), "reading", dir)? {
        let path = io(entry, "reading", dir)?.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("md"))
            && let Some(n) = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse::<u64>().ok())
        {
            numbered.push((n, path));
        }
    }
    numbered.sort();
    Ok(numbered.into_iter().map(|x| x.1).collect())
}

fn safe_relative(src: &str) -> bool {
    !src.contains("://")
        && !src.starts_with(['/', '\\'])
        && !src.starts_with("data:")
        && !Path::new(src).components().any(|c| {
            matches!(
                c,
                std::path::Component::ParentDir | std::path::Component::Prefix(_)
            )
        })
}

impl Book {
    /// Opens a `.md` file or a directory of numbered `.md` files, loading the
    /// pictures the document refers to.
    pub fn open(path: &Path) -> Result<Book, String> {
        let (root, files) = if path.is_dir() {
            let parts = part_files(path)?;
            if parts.is_empty() {
                return Err(format!(
                    "{} holds no numbered .md files (1.md, 2.md, ...)",
                    path.display()
                ));
            }
            (path.to_path_buf(), parts)
        } else {
            (
                path.parent().map(Path::to_path_buf).unwrap_or_default(),
                vec![path.to_path_buf()],
            )
        };
        let mut sources = Vec::new();
        for f in &files {
            let text = io(fs::read_to_string(f), "reading", f)?;
            let name = f
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("1.md")
                .to_string();
            sources.push((name, text));
        }
        let mut book = Book::from_parts(&sources)?;
        let mut assets = BTreeMap::new();
        for part in &book.doc().parts {
            for block in &part.blocks {
                if let Block::Object(o) = block
                    && let ObjectKind::Image { src, .. } = &o.kind
                    && safe_relative(src)
                    && let Ok(bytes) = fs::read(root.join(src))
                {
                    assets.insert(src.clone(), bytes);
                }
            }
        }
        book.assets = assets;
        Ok(book)
    }

    /// Saves to a `.md` file, or to a directory as numbered files when the
    /// path has no `.md` extension. Pictures are written beside the document.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let single = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("md"));
        let root = if single {
            let root = path.parent().map(Path::to_path_buf).unwrap_or_default();
            if !root.as_os_str().is_empty() {
                io(fs::create_dir_all(&root), "creating", &root)?;
            }
            io(fs::write(path, self.to_markdown()), "writing", path)?;
            root
        } else {
            io(fs::create_dir_all(path), "creating", path)?;
            let parts = self.to_parts();
            // Remove numbered files that are no longer part of the document.
            for old in part_files(path)? {
                let name = old
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
                    .to_string();
                if !parts.iter().any(|(n, _)| *n == name) {
                    io(fs::remove_file(&old), "removing", &old)?;
                }
            }
            for (name, text) in &parts {
                let file = path.join(name);
                io(fs::write(&file, text), "writing", &file)?;
            }
            path.to_path_buf()
        };
        for (rel, bytes) in &self.assets {
            if !safe_relative(rel) {
                continue;
            }
            let file = root.join(rel);
            if let Some(dir) = file.parent() {
                io(fs::create_dir_all(dir), "creating", dir)?;
            }
            if fs::read(&file).ok().as_deref() != Some(bytes.as_slice()) {
                io(fs::write(&file, bytes), "writing", &file)?;
            }
        }
        Ok(())
    }
}

impl Book {
    /// Splits the document into one file per page (`1.md`, `2.md`, ...),
    /// turning page breaks into file boundaries.
    pub fn split_pages(&mut self) -> Result<(), String> {
        self.transact(|b| {
            let doc = b.doc_mut();
            let mut parts: Vec<Part> = Vec::new();
            let mut current: Vec<Block> = Vec::new();
            for part in std::mem::take(&mut doc.parts) {
                for block in part.blocks {
                    if matches!(block, Block::PageBreak) {
                        parts.push(Part {
                            name: String::new(),
                            blocks: std::mem::take(&mut current),
                        });
                    } else {
                        current.push(block);
                    }
                }
                parts.push(Part {
                    name: String::new(),
                    blocks: std::mem::take(&mut current),
                });
            }
            parts.retain(|p| !p.blocks.is_empty());
            if parts.is_empty() {
                parts.push(Part::default());
            }
            for (i, p) in parts.iter_mut().enumerate() {
                p.name = format!("{}.md", i + 1);
            }
            doc.parts = parts;
            Ok(())
        })
    }

    /// Joins all files into one, with page breaks where the files met.
    pub fn join_pages(&mut self) -> Result<(), String> {
        self.transact(|b| {
            let doc = b.doc_mut();
            let mut blocks = Vec::new();
            for (i, part) in std::mem::take(&mut doc.parts).into_iter().enumerate() {
                if i > 0 {
                    blocks.push(Block::PageBreak);
                }
                blocks.extend(part.blocks);
            }
            doc.parts = vec![Part {
                name: "1.md".into(),
                blocks,
            }];
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mdxl-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn single_file_and_directory_round_trip() {
        let dir = temp_dir("fs");
        let src = "# One\n\n| a |\n|---|\n| 1 |\n\n![p](image/p.png)\n\n+++\n\n# Two\n\n| b |\n|---|\n| `=One!A2+1` |\n";
        let mut book = Book::from_markdown(src).unwrap();
        book.assets.insert("image/p.png".into(), vec![1, 2, 3]);

        let file = dir.join("book.md");
        book.save(&file).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), src);
        assert_eq!(fs::read(dir.join("image/p.png")).unwrap(), vec![1, 2, 3]);
        let opened = Book::open(&file).unwrap();
        assert_eq!(opened.assets.get("image/p.png"), Some(&vec![1, 2, 3]));

        // Split into numbered files and back.
        book.split_pages().unwrap();
        let folder = dir.join("book");
        book.save(&folder).unwrap();
        assert!(folder.join("1.md").exists() && folder.join("2.md").exists());
        assert!(
            !fs::read_to_string(folder.join("1.md"))
                .unwrap()
                .contains("+++")
        );
        let mut opened = Book::open(&folder).unwrap();
        assert_eq!(opened.sheet_names(), vec!["One", "Two"]);
        assert_eq!(opened.value(1, 2, 1), crate::book::Value::Number(2.0));
        assert_eq!(opened.to_markdown(), src);
        opened.join_pages().unwrap();
        assert_eq!(opened.to_parts().len(), 1);
        assert_eq!(opened.to_markdown(), src);

        // Saving fewer pages removes the stale numbered file.
        opened.save(&folder).unwrap();
        assert!(!folder.join("2.md").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsafe_asset_paths_are_ignored() {
        assert!(safe_relative("image/a.png"));
        assert!(!safe_relative("../secret.png"));
        assert!(!safe_relative("/etc/passwd"));
        assert!(!safe_relative("https://example.com/a.png"));
    }
}
