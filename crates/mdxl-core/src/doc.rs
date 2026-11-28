//! Everything in a workbook that is not cell data: the Markdown around the
//! tables, floating objects, page setup and the style details the engine
//! cannot hold. Kept in one cheaply clonable value so it can be snapshotted
//! for undo.

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::page::PageSetup;
use crate::refs::Rect;
use crate::style::{DEFAULT_FONT, DEFAULT_SIZE, Extra};

/// Default column width and row height in CSS pixels.
pub const DEFAULT_COL_PX: f64 = 72.0;
pub const DEFAULT_ROW_PX: f64 = 20.0;

#[derive(Clone, Debug, PartialEq)]
pub enum ObjectKind {
    /// A diagram, chart or shape, described in Mermaid.
    Mermaid { code: String },
    /// A picture stored next to the document (normally under `image/`).
    Image {
        alt: String,
        src: String,
        title: Option<String>,
    },
}

/// Something that floats over a sheet: the Markdown counterpart of an Excel object.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    pub id: u64,
    pub kind: ObjectKind,
    /// Anchor cell `(row, col)` in the owning sheet. `None` flows after the data.
    pub at: Option<(i32, i32)>,
    /// Offset from the anchor cell's top-left corner, in pixels.
    pub offset: (f64, f64),
    /// Size in pixels; `None` uses the natural size.
    pub size: Option<(f64, f64)>,
    /// Settings this version does not understand, kept as written.
    pub unknown: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Heading {
        level: u8,
        text: String,
    },
    /// Prose and anything else, verbatim.
    Text(String),
    /// A table; the cells live in the engine sheet with this id.
    Table {
        sheet_id: u32,
    },
    Object(Object),
    PageBreak,
}

/// One source file. A single-file document has exactly one part.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub name: String,
    pub blocks: Vec<Block>,
}

/// Per-sheet settings beyond what the engine stores.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SheetMeta {
    pub features: crate::features::Features,
    pub extras: BTreeMap<(i32, i32), Extra>,
    /// Extras for whole columns / rows: `(first, last, extra)`; later entries win.
    pub col_extras: Vec<(i32, i32, Extra)>,
    pub row_extras: Vec<(i32, i32, Extra)>,
    /// The name is spelled out with `name:` instead of coming from a heading.
    pub explicit_name: bool,
    pub default_col: Option<f64>,
    pub default_row: Option<f64>,
    pub page: PageSetup,
    pub print_area: Option<Rect>,
    pub repeat_rows: Option<(i32, i32)>,
    pub repeat_cols: Option<(i32, i32)>,
    /// Manual page breaks: a break follows each listed row / column.
    pub page_break_preview: bool,
    pub row_breaks: Vec<i32>,
    pub col_breaks: Vec<i32>,
    pub unknown: Vec<(String, String)>,
}

/// One top-level entry of the YAML front matter.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontEntry {
    pub key: String,
    /// The lines as written, including the `key:` line.
    pub raw: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub title: Option<String>,
    /// Front matter entries other than `title` and `mdxl`, preserved verbatim.
    pub front: Vec<FrontEntry>,
    pub had_front_matter: bool,
    pub page: PageSetup,
    pub font: String,
    pub font_size: f64,
    pub default_col: f64,
    pub default_row: f64,
    /// Settings under `mdxl:` this version does not understand.
    pub unknown: Vec<(String, String)>,
    pub parts: Vec<Part>,
    pub sheets: BTreeMap<u32, Arc<SheetMeta>>,
}

impl Default for Doc {
    fn default() -> Self {
        Doc {
            title: None,
            front: Vec::new(),
            had_front_matter: false,
            page: PageSetup::default(),
            font: DEFAULT_FONT.to_string(),
            font_size: DEFAULT_SIZE,
            default_col: DEFAULT_COL_PX,
            default_row: DEFAULT_ROW_PX,
            unknown: Vec::new(),
            parts: vec![Part {
                name: "1.md".into(),
                blocks: Vec::new(),
            }],
            sheets: BTreeMap::new(),
        }
    }
}

impl Doc {
    pub fn meta(&self, sheet_id: u32) -> Option<&SheetMeta> {
        self.sheets.get(&sheet_id).map(|m| m.as_ref())
    }

    pub fn meta_mut(&mut self, sheet_id: u32) -> &mut SheetMeta {
        Arc::make_mut(self.sheets.entry(sheet_id).or_default())
    }

    /// Location `(part, block)` of the table block for a sheet.
    pub fn table_pos(&self, sheet_id: u32) -> Option<(usize, usize)> {
        for (pi, part) in self.parts.iter().enumerate() {
            for (bi, b) in part.blocks.iter().enumerate() {
                if matches!(b, Block::Table { sheet_id: id } if *id == sheet_id) {
                    return Some((pi, bi));
                }
            }
        }
        None
    }

    /// The heading that names a sheet: the nearest one above its table, unless
    /// another table sits in between.
    pub fn name_heading(&self, sheet_id: u32) -> Option<(usize, usize)> {
        let (pi, bi) = self.table_pos(sheet_id)?;
        for i in (0..bi).rev() {
            match &self.parts[pi].blocks[i] {
                Block::Heading { .. } => return Some((pi, i)),
                Block::Table { .. } => return None,
                _ => {}
            }
        }
        None
    }

    /// The sheet an object belongs to: the nearest table before it in the same
    /// file, or failing that the first table after it.
    pub fn owner_of(&self, part: usize, block: usize) -> Option<u32> {
        let blocks = &self.parts.get(part)?.blocks;
        for b in blocks[..block.min(blocks.len())].iter().rev() {
            if let Block::Table { sheet_id } = b {
                return Some(*sheet_id);
            }
        }
        for b in blocks.iter().skip(block + 1) {
            if let Block::Table { sheet_id } = b {
                return Some(*sheet_id);
            }
        }
        None
    }

    /// All objects owned by a sheet, with their positions in the document.
    pub fn objects_of(&self, sheet_id: u32) -> Vec<(usize, usize, &Object)> {
        let mut out = Vec::new();
        for (pi, part) in self.parts.iter().enumerate() {
            for (bi, b) in part.blocks.iter().enumerate() {
                if let Block::Object(o) = b
                    && self.owner_of(pi, bi) == Some(sheet_id)
                {
                    out.push((pi, bi, o));
                }
            }
        }
        out
    }

    pub fn find_object(&self, id: u64) -> Option<(usize, usize)> {
        for (pi, part) in self.parts.iter().enumerate() {
            for (bi, b) in part.blocks.iter().enumerate() {
                if matches!(b, Block::Object(o) if o.id == id) {
                    return Some((pi, bi));
                }
            }
        }
        None
    }
}

// --- Front matter -----------------------------------------------------------

fn yaml_unquote(v: &str) -> String {
    let t = v.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        let mut out = String::new();
        let mut chars = t[1..t.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(o) => out.push(o),
                    None => {}
                }
            } else {
                out.push(c);
            }
        }
        return out;
    }
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        return t[1..t.len() - 1].replace("''", "'");
    }
    // A trailing comment on a plain scalar.
    match t.find(" #") {
        Some(i) => t[..i].trim_end().to_string(),
        None => t.to_string(),
    }
}

fn yaml_quote(v: &str) -> String {
    let plain = !v.is_empty()
        && v == v.trim()
        && !v.contains(": ")
        && !v.contains(" #")
        && !v.ends_with(':')
        && !v.contains(['\n', '"', '\\'])
        && !v.starts_with([
            '&', '*', '!', '|', '>', '\'', '%', '@', '`', '#', '-', '?', '[', ']', '{', '}', ',',
        ])
        && !matches!(
            v.to_ascii_lowercase().as_str(),
            "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "~"
        )
        && v.parse::<f64>().is_err();
    if plain {
        v.to_string()
    } else {
        format!(
            "\"{}\"",
            v.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
        )
    }
}

/// Settings found under the `mdxl:` key; nested maps are flattened to `a.b`.
pub type Settings = Vec<(String, String)>;

/// Reads front matter into `(title, mdxl settings, other entries)`.
///
/// Only the small YAML subset mdxl itself writes is interpreted; every other
/// top-level entry is carried through untouched.
pub fn parse_front(text: &str) -> (Option<String>, Settings, Vec<FrontEntry>) {
    let mut title = None;
    let mut settings = Vec::new();
    let mut others: Vec<FrontEntry> = Vec::new();
    let mut entries: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text.lines() {
        let top_level =
            !line.starts_with([' ', '\t']) && !line.trim().is_empty() && !line.starts_with('#');
        if top_level && let Some((k, _)) = line.split_once(':') {
            entries.push((k.trim().to_string(), vec![line]));
        } else if let Some(last) = entries.last_mut() {
            last.1.push(line);
        } else {
            entries.push((String::new(), vec![line]));
        }
    }
    for (key, lines) in entries {
        match key.as_str() {
            "title" if lines.len() == 1 => {
                let v = lines[0].split_once(':').map(|x| x.1).unwrap_or("");
                title = Some(yaml_unquote(v));
            }
            "mdxl" => {
                let mut parent: Option<(usize, String)> = None;
                for line in &lines[1..] {
                    if line.trim().is_empty() || line.trim_start().starts_with('#') {
                        continue;
                    }
                    let indent = line.len() - line.trim_start().len();
                    let Some((k, v)) = line.trim().split_once(':') else {
                        continue;
                    };
                    let k = yaml_unquote(k);
                    if let Some((pi, pk)) = &parent {
                        if indent > *pi {
                            settings.push((format!("{pk}.{k}"), yaml_unquote(v)));
                            continue;
                        }
                        parent = None;
                    }
                    if v.trim().is_empty() {
                        parent = Some((indent, k));
                    } else {
                        settings.push((k, yaml_unquote(v)));
                    }
                }
            }
            _ => others.push(FrontEntry {
                key,
                raw: lines.join("\n"),
            }),
        }
    }
    (title, settings, others)
}

/// Writes front matter (without the `---` fences). Empty when there is nothing to say.
pub fn write_front(title: Option<&str>, settings: &Settings, others: &[FrontEntry]) -> String {
    let mut out = Vec::new();
    if let Some(t) = title {
        out.push(format!("title: {}", yaml_quote(t)));
    }
    for e in others {
        out.push(e.raw.trim_end().to_string());
    }
    if !settings.is_empty() {
        out.push("mdxl:".to_string());
        let mut open: Option<String> = None;
        for (k, v) in settings {
            match k.split_once('.') {
                Some((parent, child)) => {
                    if open.as_deref() != Some(parent) {
                        out.push(format!("  {parent}:"));
                        open = Some(parent.to_string());
                    }
                    out.push(format!("    {}: {}", yaml_quote(child), yaml_quote(v)));
                }
                None => {
                    open = None;
                    out.push(format!("  {k}: {}", yaml_quote(v)));
                }
            }
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter_round_trip() {
        let src = "title: \"見積書: 2024\"\ntags:\n  - a\n  - b\nmdxl:\n  page: A4 landscape\n  header: \"&L見積書 &R&D\"\n  names:\n    TaxRate: Sheet1!$B$1\nauthor: me";
        let (title, settings, others) = parse_front(src);
        assert_eq!(title.as_deref(), Some("見積書: 2024"));
        assert_eq!(
            settings,
            vec![
                ("page".to_string(), "A4 landscape".to_string()),
                ("header".to_string(), "&L見積書 &R&D".to_string()),
                ("names.TaxRate".to_string(), "Sheet1!$B$1".to_string()),
            ]
        );
        assert_eq!(others.len(), 2);
        assert_eq!(others[0].raw, "tags:\n  - a\n  - b");
        let written = write_front(title.as_deref(), &settings, &others);
        let (t2, s2, o2) = parse_front(&written);
        assert_eq!((t2, s2, o2), (title, settings, others));
    }

    #[test]
    fn yaml_scalars() {
        for v in [
            "plain",
            "with: colon",
            "#hash",
            "10",
            "true",
            " lead",
            "quote\"d",
            "a # b",
            "&L&P",
        ] {
            assert_eq!(yaml_unquote(&yaml_quote(v)), v, "{v}");
        }
    }

    #[test]
    fn ownership() {
        let mut doc = Doc::default();
        let obj = |id| {
            Block::Object(Object {
                id,
                kind: ObjectKind::Mermaid { code: "pie".into() },
                at: None,
                offset: (0.0, 0.0),
                size: None,
                unknown: vec![],
            })
        };
        doc.parts[0].blocks = vec![
            obj(1),
            Block::Heading {
                level: 2,
                text: "A".into(),
            },
            Block::Table { sheet_id: 10 },
            obj(2),
            Block::Table { sheet_id: 11 },
            obj(3),
        ];
        assert_eq!(doc.owner_of(0, 0), Some(10));
        assert_eq!(doc.owner_of(0, 3), Some(10));
        assert_eq!(doc.owner_of(0, 5), Some(11));
        assert_eq!(doc.name_heading(10), Some((0, 1)));
        assert_eq!(doc.name_heading(11), None);
        assert_eq!(doc.objects_of(10).len(), 2);
    }
}
