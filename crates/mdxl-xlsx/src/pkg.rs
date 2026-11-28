//! Reading the parts of an OOXML package (a zip file).
//!
//! The archive comes from outside, so every read is capped: a single part,
//! and all parts together, may only inflate to a bounded size no matter what
//! the zip headers claim.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use crate::xml;

/// Largest XML part that is parsed.
pub const MAX_XML: u64 = 256 << 20;
/// Largest picture that is carried over.
pub const MAX_MEDIA: u64 = 64 << 20;
/// Everything read from one package.
const MAX_TOTAL: u64 = 1 << 30;
const MAX_ENTRIES: usize = 100_000;

pub struct Package<'a> {
    zip: zip::ZipArchive<Cursor<&'a [u8]>>,
    /// Lower-cased part name -> name as stored. Part names are
    /// case-insensitive and some producers are sloppy about it.
    names: HashMap<String, String>,
    budget: u64,
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Package<'a>, String> {
        let zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| format!("not an xlsx file: {e}"))?;
        if zip.len() > MAX_ENTRIES {
            return Err("not an xlsx file: too many entries".to_string());
        }
        let names = zip
            .file_names()
            .filter_map(|n| n.ok())
            .map(|n| (n.to_lowercase(), n.into_owned()))
            .collect();
        Ok(Package {
            zip,
            names,
            budget: MAX_TOTAL,
        })
    }

    pub fn has(&self, part: &str) -> bool {
        self.names.contains_key(&part.to_lowercase())
    }

    /// Reads a part; `Ok(None)` when it does not exist.
    pub fn read(&mut self, part: &str, limit: u64) -> Result<Option<Vec<u8>>, String> {
        let Some(name) = self.names.get(&part.to_lowercase()).cloned() else {
            return Ok(None);
        };
        let file = self
            .zip
            .by_name(&name)
            .map_err(|e| format!("{part}: {e}"))?;
        let cap = limit.min(self.budget);
        let mut out = Vec::new();
        // One byte past the cap tells "exactly at the limit" from "too big".
        file.take(cap + 1)
            .read_to_end(&mut out)
            .map_err(|e| format!("{part}: {e}"))?;
        if out.len() as u64 > cap {
            return Err(format!("{part}: too large"));
        }
        self.budget -= out.len() as u64;
        Ok(Some(out))
    }

    /// True when the whole package inflates to at most `limit` bytes. Zip
    /// headers can lie about sizes, so this actually inflates everything.
    pub fn inflates_within(&mut self, limit: u64) -> bool {
        let mut total = 0u64;
        for i in 0..self.zip.len() {
            let Ok(file) = self.zip.by_index(i) else {
                return false;
            };
            match std::io::copy(&mut file.take(limit - total + 1), &mut std::io::sink()) {
                Ok(n) => total += n,
                Err(_) => return false,
            }
            if total > limit {
                return false;
            }
        }
        true
    }

    /// Reads an XML part as text.
    pub fn read_text(&mut self, part: &str) -> Result<Option<String>, String> {
        let Some(bytes) = self.read(part, MAX_XML)? else {
            return Ok(None);
        };
        Ok(Some(decode(bytes)))
    }

    /// The relationships of a part, by id.
    pub fn rels(&mut self, part: &str) -> HashMap<String, Rel> {
        let mut out = HashMap::new();
        let Ok(Some(text)) = self.read_text(&rels_part(part)) else {
            return out;
        };
        let Ok(doc) = xml::parse(&text) else {
            return out;
        };
        for r in xml::children(doc.root_element(), "Relationship") {
            let (Some(id), Some(target)) = (r.attribute("Id"), r.attribute("Target")) else {
                continue;
            };
            let external = r.attribute("TargetMode") == Some("External");
            out.insert(
                id.to_string(),
                Rel {
                    kind: r
                        .attribute("Type")
                        .unwrap_or("")
                        .rsplit('/')
                        .next()
                        .unwrap_or("")
                        .to_string(),
                    target: if external {
                        target.to_string()
                    } else {
                        resolve(part, target)
                    },
                    external,
                },
            );
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rel {
    /// Last segment of the relationship type (`drawing`, `image`, `chart`).
    pub kind: String,
    /// Part name inside the package, or the URL when external.
    pub target: String,
    pub external: bool,
}

fn decode(bytes: Vec<u8>) -> String {
    let utf16 = |be: bool| {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|b| {
                if be {
                    u16::from_be_bytes([b[0], b[1]])
                } else {
                    u16::from_le_bytes([b[0], b[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return utf16(false);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return utf16(true);
    }
    match String::from_utf8(bytes) {
        Ok(s) => s,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    }
}

/// `xl/worksheets/sheet1.xml` -> `xl/worksheets/_rels/sheet1.xml.rels`.
pub fn rels_part(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

/// Resolves a relationship target against the part that refers to it.
pub fn resolve(part: &str, target: &str) -> String {
    let mut segs: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        let mut dir: Vec<&str> = part.split('/').collect();
        dir.pop();
        dir
    };
    for s in target.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                segs.pop();
            }
            other => segs.push(other),
        }
    }
    segs.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_names() {
        assert_eq!(
            rels_part("xl/worksheets/sheet1.xml"),
            "xl/worksheets/_rels/sheet1.xml.rels"
        );
        assert_eq!(rels_part("workbook.xml"), "_rels/workbook.xml.rels");
        assert_eq!(
            resolve("xl/worksheets/sheet1.xml", "../drawings/drawing1.xml"),
            "xl/drawings/drawing1.xml"
        );
        assert_eq!(
            resolve("xl/workbook.xml", "worksheets/sheet1.xml"),
            "xl/worksheets/sheet1.xml"
        );
        assert_eq!(
            resolve("xl/workbook.xml", "/xl/styles.xml"),
            "xl/styles.xml"
        );
        assert_eq!(resolve("a.xml", "../../x.xml"), "x.xml");
    }

    #[test]
    fn text_encodings() {
        assert_eq!(decode(b"<a/>".to_vec()), "<a/>");
        assert_eq!(decode(vec![0xFF, 0xFE, b'<', 0, b'a', 0]), "<a");
        assert_eq!(decode(vec![0xFE, 0xFF, 0, b'<', 0, b'a']), "<a");
        assert_eq!(decode(vec![b'a', 0xFF]), "a\u{FFFD}");
    }

    #[test]
    fn garbage_is_an_error() {
        assert!(Package::open(b"not a zip").is_err());
        assert!(Package::open(&[]).is_err());
    }
}
