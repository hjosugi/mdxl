//! State shared by everything that writes Typst for one export: the fonts,
//! the interned text styles, the virtual files and the notes for the user.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use mdxl_core::{Book, Object, ObjectKind};

use crate::fonts::FontSet;
use crate::typ::{lit, num, pt, rgb};

/// How a run of text is set.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TextStyle {
    /// Index into the font-list table.
    pub fonts: usize,
    /// Size in thousandths of a point.
    pub size_milli: i64,
    pub bold: bool,
    pub italic: bool,
    pub underline: u8,
    pub strike: bool,
    /// `#RRGGBB`; empty for black.
    pub color: String,
    /// Use the font's vertical glyph forms (stacked text).
    pub vertical: bool,
}

#[derive(Default)]
pub(crate) struct StyleTable {
    font_lists: Vec<String>,
    font_ids: HashMap<String, usize>,
    styles: Vec<TextStyle>,
    style_ids: HashMap<TextStyle, usize>,
}

impl StyleTable {
    /// The id of a Typst font list such as `("Noto Sans CJK JP",)`.
    pub fn font_list(&mut self, chain: &[String]) -> usize {
        let expr = if chain.is_empty() {
            "()".to_string()
        } else {
            format!(
                "({},)",
                chain.iter().map(|f| lit(f)).collect::<Vec<_>>().join(", ")
            )
        };
        if let Some(id) = self.font_ids.get(&expr) {
            return *id;
        }
        let id = self.font_lists.len();
        self.font_ids.insert(expr.clone(), id);
        self.font_lists.push(expr);
        id
    }

    /// The name of the Typst function that applies `style` to its argument.
    pub fn style(&mut self, style: TextStyle) -> String {
        if let Some(id) = self.style_ids.get(&style) {
            return format!("s{id}");
        }
        let id = self.styles.len();
        self.style_ids.insert(style.clone(), id);
        self.styles.push(style);
        format!("s{id}")
    }

    /// `#let` definitions for everything handed out so far.
    pub fn definitions(&self) -> String {
        let mut out = String::new();
        for (i, f) in self.font_lists.iter().enumerate() {
            out.push_str(&format!("#let f{i} = {f}\n"));
        }
        for (i, s) in self.styles.iter().enumerate() {
            let mut args = Vec::new();
            if self.font_lists[s.fonts] != "()" {
                args.push(format!("font: f{}", s.fonts));
            }
            args.push(format!("size: {}pt", num(s.size_milli as f64 / 1000.0)));
            if s.bold {
                args.push("weight: \"bold\"".into());
            }
            if s.italic {
                args.push("style: \"italic\"".into());
            }
            if !s.color.is_empty() {
                args.push(format!("fill: {}", rgb(&s.color)));
            }
            if s.vertical {
                args.push("features: (\"vert\",)".into());
            }
            let mut body = "b".to_string();
            if s.strike {
                body = format!("strike(stroke: 0.05em, {body})");
            }
            match s.underline {
                1 => body = format!("underline(offset: 0.1em, stroke: 0.05em, {body})"),
                2 => {
                    body = format!(
                        "underline(offset: 0.22em, stroke: 0.04em, underline(offset: 0.1em, stroke: 0.04em, {body}))"
                    )
                }
                _ => {}
            }
            out.push_str(&format!(
                "#let s{i}(b) = text({}, {body})\n",
                args.join(", ")
            ));
        }
        out
    }
}

/// Files the generated source refers to.
#[derive(Default)]
pub(crate) struct Files {
    pub list: Vec<(String, Arc<Vec<u8>>)>,
    by_key: HashMap<String, String>,
}

impl Files {
    /// Registers `bytes` under a fresh path with the given extension, once per key.
    pub fn add(
        &mut self,
        key: &str,
        dir: &str,
        ext: &str,
        bytes: impl FnOnce() -> Vec<u8>,
    ) -> String {
        if let Some(p) = self.by_key.get(key) {
            return p.clone();
        }
        let path = format!("{dir}/{}.{ext}", self.list.len());
        self.list.push((path.clone(), Arc::new(bytes())));
        self.by_key.insert(key.to_string(), path.clone());
        path
    }

    /// Registers a file under an exact path.
    pub fn add_exact(&mut self, path: &str, bytes: Vec<u8>) {
        self.list.push((path.to_string(), Arc::new(bytes)));
    }
}

/// An image Typst can load, by its magic bytes.
pub(crate) fn image_format(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF8") {
        Some("gif")
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some("webp")
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
        (head.contains("<svg")).then_some("svg")
    }
}

/// A picture ready to be placed: the Typst expression loading it and its
/// natural size in CSS pixels.
#[derive(Clone, Debug)]
pub(crate) struct Picture {
    pub path: String,
    pub format: &'static str,
    pub natural: (f64, f64),
}

pub(crate) struct Shared<'a> {
    pub book: &'a Book,
    pub fonts: &'a FontSet,
    pub styles: RefCell<StyleTable>,
    pub files: RefCell<Files>,
    notes: RefCell<BTreeSet<String>>,
    note_order: RefCell<Vec<String>>,
    /// Virtual paths of pictures Typst could not decode on an earlier attempt.
    pub broken: HashSet<String>,
    pictures: RefCell<HashMap<u64, Result<Picture, String>>>,
    /// Font list for text that has no style of its own (prose, headings, charts).
    pub base_chain: Vec<String>,
}

impl<'a> Shared<'a> {
    pub fn new(book: &'a Book, fonts: &'a FontSet, broken: HashSet<String>) -> Shared<'a> {
        let base_chain = fonts.resolve(&book.doc().font).chain;
        Shared {
            book,
            fonts,
            styles: RefCell::default(),
            files: RefCell::default(),
            notes: RefCell::default(),
            note_order: RefCell::default(),
            broken,
            pictures: RefCell::default(),
            base_chain,
        }
    }

    /// Records something the user should know; repeated notes are kept once.
    pub fn note(&self, text: String) {
        if self.notes.borrow_mut().insert(text.clone()) {
            self.note_order.borrow_mut().push(text);
        }
    }

    pub fn notes(&self) -> Vec<String> {
        self.note_order.borrow().clone()
    }

    /// The font list expression (`f3`) for a requested family.
    pub fn font_list(&self, family: &str) -> String {
        let chain = self.fonts.resolve(family).chain;
        format!("f{}", self.styles.borrow_mut().font_list(&chain))
    }

    pub fn base_font_list(&self) -> String {
        format!("f{}", self.styles.borrow_mut().font_list(&self.base_chain))
    }

    /// Loads an object's picture: a Mermaid block rendered to SVG, or an asset.
    pub fn picture(&self, owner: Option<u32>, obj: &Object) -> Result<Picture, String> {
        if let Some(p) = self.pictures.borrow().get(&obj.id) {
            return p.clone();
        }
        let result = self.load_picture(owner, obj);
        if let Err(e) = &result {
            self.note(e.clone());
        }
        self.pictures.borrow_mut().insert(obj.id, result.clone());
        result
    }

    fn load_picture(&self, owner: Option<u32>, obj: &Object) -> Result<Picture, String> {
        match &obj.kind {
            ObjectKind::Mermaid { code } => {
                let svg = mdxl_core::mermaid::render(self.book, owner, code)
                    .map_err(|e| format!("a Mermaid diagram could not be rendered: {e}"))?;
                let natural = mdxl_core::mermaid::svg_size(&svg).unwrap_or((480.0, 320.0));
                let svg = self.prepare_svg(&svg, natural);
                let path = self.files.borrow_mut().add(
                    &format!("mermaid:{}", obj.id),
                    "chart",
                    "svg",
                    || svg.into_bytes(),
                );
                if self.broken.contains(&path) {
                    return Err("a Mermaid diagram could not be embedded".into());
                }
                Ok(Picture {
                    path,
                    format: "svg",
                    natural,
                })
            }
            ObjectKind::Image { src, .. } => self.asset_picture(src),
        }
    }

    /// A picture stored with the workbook.
    pub fn asset_picture(&self, src: &str) -> Result<Picture, String> {
        let bytes = self
            .book
            .assets
            .get(src)
            .ok_or_else(|| format!("image '{src}' is missing from the workbook"))?;
        let format = image_format(bytes)
            .ok_or_else(|| format!("image '{src}' is in a format the PDF export cannot embed"))?;
        let natural = mdxl_core::assets::image_size(bytes).unwrap_or((320.0, 240.0));
        let path = self
            .files
            .borrow_mut()
            .add(&format!("asset:{src}"), "image", format, || bytes.clone());
        if self.broken.contains(&path) {
            return Err(format!("image '{src}' could not be decoded"));
        }
        Ok(Picture {
            path,
            format,
            natural,
        })
    }

    /// Makes a chart's SVG use the document's fonts and gives it a definite
    /// size, so Japanese labels are set in a Japanese face instead of
    /// whatever covers the glyphs first.
    fn prepare_svg(&self, svg: &str, natural: (f64, f64)) -> String {
        let families: Vec<String> = self
            .base_chain
            .iter()
            .map(|f| f.replace(['"', '\'', ',', '<', '>', '&'], ""))
            .collect();
        let mut out = svg.to_string();
        if !families.is_empty() {
            let lead = families.join(",");
            out = out.replace("font-family=\"", &format!("font-family=\"{lead},"));
            out = out.replace("font-family:", &format!("font-family:{lead},"));
        }
        // `width="100%"` means "as wide as the container"; the picture is
        // sized by the exporter, so state the natural size outright.
        if let Some(end) = out.find('>')
            && out[..end].contains("width=\"100%\"")
        {
            let head = out[..end].replace(
                "width=\"100%\"",
                &format!("width=\"{}\" height=\"{}\"", num(natural.0), num(natural.1)),
            );
            out = format!("{head}{}", &out[end..]);
        }
        out
    }

    /// Typst code drawing a picture in a `w` x `h` pixel box (already scaled
    /// to points by `k`), or a labelled placeholder when it cannot be shown.
    pub fn picture_expr(
        &self,
        picture: &Result<Picture, String>,
        label: &str,
        w_pt: f64,
        h_pt: f64,
    ) -> String {
        match picture {
            Ok(p) => format!(
                "image({}, format: {}, width: {}, height: {}, fit: \"contain\")",
                lit(&format!("/{}", p.path)),
                lit(p.format),
                pt(w_pt),
                pt(h_pt)
            ),
            Err(_) => format!("mdxl-missing({}, {}, {})", pt(w_pt), pt(h_pt), lit(label)),
        }
    }
}

/// Natural size of a picture in points when the object gives none.
pub(crate) fn object_size(obj: &Object, picture: &Result<Picture, String>) -> (f64, f64) {
    obj.size.unwrap_or(match picture {
        Ok(p) => p.natural,
        Err(_) => (320.0, 120.0),
    })
}

/// The text standing in for an object that cannot be drawn.
pub(crate) fn object_label(obj: &Object) -> String {
    match &obj.kind {
        ObjectKind::Mermaid { .. } => "Mermaid".to_string(),
        ObjectKind::Image { alt, src, .. } => {
            if alt.is_empty() {
                src.clone()
            } else {
                alt.clone()
            }
        }
    }
}
