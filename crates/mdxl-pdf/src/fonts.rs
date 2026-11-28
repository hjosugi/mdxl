//! Font discovery, substitution and text measurement.
//!
//! A workbook names fonts that may not exist on the machine doing the export
//! (a sheet made on Windows asks for "Yu Gothic" or "ＭＳ Ｐゴシック"). Each
//! requested family is mapped to an installed one through a fallback chain,
//! and every substitution is reported so the user knows why the output may
//! differ from Excel's.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use typst::foundations::Bytes;
use typst::layout::Abs;
use typst::text::{
    Font, FontBook, FontInstance, FontStretch, FontStyle, FontVariant, FontVariations, FontWeight,
};
use typst::utils::LazyHash;
use typst_kit::fonts::FontStore;

/// Sans-serif Japanese faces, best match for Excel's defaults first.
const GOTHIC: &[&str] = &[
    "Yu Gothic",
    "YuGothic",
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "Hiragino Sans",
    "Hiragino Kaku Gothic ProN",
    "Meiryo",
    "MS PGothic",
    "IPAPGothic",
    "IPAGothic",
    "IPAexGothic",
    "BIZ UDPGothic",
    "Source Han Sans JP",
    "Source Han Sans",
    "TakaoPGothic",
    "VL PGothic",
];

const MINCHO: &[&str] = &[
    "Yu Mincho",
    "YuMincho",
    "Noto Serif CJK JP",
    "Noto Serif JP",
    "Hiragino Mincho ProN",
    "MS PMincho",
    "IPAPMincho",
    "IPAMincho",
    "IPAexMincho",
    "BIZ UDPMincho",
    "Source Han Serif JP",
    "Source Han Serif",
    "TakaoPMincho",
];

const MONO: &[&str] = &[
    "MS Gothic",
    "Noto Sans Mono CJK JP",
    "Osaka-Mono",
    "IPAGothic",
    "BIZ UDGothic",
    "VL Gothic",
    "TakaoGothic",
];

/// Latin faces for text that has no Japanese in it and no usable font.
const LATIN: &[&str] = &[
    "Arial",
    "Helvetica",
    "Liberation Sans",
    "DejaVu Sans",
    "Noto Sans",
    "Libertinus Serif",
];

/// Localised family names and the names fonts carry in their English `name`
/// records, which is what the font book is keyed by.
const ALIASES: &[(&str, &str)] = &[
    ("MS Pゴシック", "MS PGothic"),
    ("MS ゴシック", "MS Gothic"),
    ("MS P明朝", "MS PMincho"),
    ("MS 明朝", "MS Mincho"),
    ("MS UI Gothic", "MS UI Gothic"),
    ("游ゴシック", "Yu Gothic"),
    ("游ゴシック Medium", "Yu Gothic Medium"),
    ("游ゴシック Light", "Yu Gothic Light"),
    ("游明朝", "Yu Mincho"),
    ("メイリオ", "Meiryo"),
    ("ヒラギノ角ゴシック", "Hiragino Sans"),
    ("ヒラギノ角ゴ ProN", "Hiragino Kaku Gothic ProN"),
    ("ヒラギノ角ゴ Pro", "Hiragino Kaku Gothic Pro"),
    ("ヒラギノ明朝 ProN", "Hiragino Mincho ProN"),
    ("ヒラギノ明朝 Pro", "Hiragino Mincho Pro"),
    ("BIZ UDゴシック", "BIZ UDGothic"),
    ("BIZ UDPゴシック", "BIZ UDPGothic"),
    ("BIZ UD明朝", "BIZ UDMincho"),
    ("BIZ UDP明朝", "BIZ UDPMincho"),
    ("IPAゴシック", "IPAGothic"),
    ("IPA Pゴシック", "IPAPGothic"),
    ("IPA明朝", "IPAMincho"),
    ("IPA P明朝", "IPAPMincho"),
    ("IPAexゴシック", "IPAexGothic"),
    ("IPAex明朝", "IPAexMincho"),
    ("源ノ角ゴシック", "Source Han Sans"),
    ("源ノ明朝", "Source Han Serif"),
];

/// Full-width ASCII to plain ASCII, so "ＭＳ Ｐゴシック" and "MS Pゴシック" agree.
fn narrow(s: &str) -> String {
    s.chars()
        .map(|c| match c as u32 {
            0xFF01..=0xFF5E => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            0x3000 => ' ',
            _ => c,
        })
        .collect::<String>()
        .trim()
        .to_string()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Gothic,
    Mincho,
    Mono,
}

/// The kind of face a family name asks for; mirrors `mdxl_core::html::font_stack`.
fn class_of(name: &str) -> Class {
    let lower = name.to_lowercase();
    let mono = lower.contains("mono")
        || lower.contains("courier")
        || lower.contains("consolas")
        || lower == "ms gothic"
        || lower == "ms ゴシック"
        || lower == "ms mincho"
        || lower == "ms 明朝";
    let mincho = lower.contains("mincho")
        || lower.contains("明朝")
        || lower.contains("serif") && !lower.contains("sans")
        || lower.contains("times")
        || lower.contains("century")
        || lower.contains("georgia");
    if mono && !lower.contains("mincho") && !lower.contains("明朝") {
        Class::Mono
    } else if mincho {
        Class::Mincho
    } else {
        Class::Gothic
    }
}

fn has_japanese(c: u32) -> bool {
    matches!(c, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x3000..=0x303F)
}

/// True when the text needs a Japanese-capable font.
pub(crate) fn needs_cjk(text: &str) -> bool {
    text.chars().any(|c| has_japanese(c as u32))
}

fn system_store() -> &'static FontStore {
    static STORE: OnceLock<FontStore> = OnceLock::new();
    STORE.get_or_init(|| {
        #[allow(unused_mut)]
        let mut store = FontStore::new();
        #[cfg(feature = "system-fonts")]
        store.extend(typst_kit::fonts::system());
        #[cfg(feature = "bundled-fonts")]
        store.extend(typst_kit::fonts::embedded());
        store
    })
}

/// A requested family mapped to what is installed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Resolved {
    /// Families to hand to Typst, most preferred first. Empty when the
    /// machine has no font at all.
    pub chain: Vec<String>,
}

type FaceKey = (String, bool, bool);

/// The fonts available to one export: what the Typst world serves.
pub(crate) struct FontData {
    base: &'static FontStore,
    /// Fonts supplied by the caller; they come first in the book.
    extra: Vec<Font>,
    own_book: Option<LazyHash<FontBook>>,
}

impl FontData {
    /// System fonts plus fonts found under `dirs` and in `data`.
    pub fn new(dirs: &[PathBuf], data: &[Vec<u8>]) -> FontData {
        let base = system_store();
        let mut extra: Vec<Font> = Vec::new();
        for bytes in data {
            extra.extend(Font::iter(Bytes::new(bytes.clone())));
        }
        for dir in dirs {
            load_dir(dir, &mut extra, 0);
        }
        let own_book = (!extra.is_empty()).then(|| {
            let mut book = FontBook::from_fonts(extra.iter());
            let mut i = 0;
            while let Some(info) = base.book().info(i) {
                book.push(info.clone());
                i += 1;
            }
            LazyHash::new(book)
        });
        FontData {
            base,
            extra,
            own_book,
        }
    }

    pub fn book(&self) -> &LazyHash<FontBook> {
        self.own_book.as_ref().unwrap_or_else(|| self.base.book())
    }

    pub fn font(&self, index: usize) -> Option<Font> {
        match self.extra.get(index) {
            Some(f) => Some(f.clone()),
            None => self.base.font(index.checked_sub(self.extra.len())?),
        }
    }
}

/// Family resolution and measurement over a [`FontData`].
pub(crate) struct FontSet {
    data: Arc<FontData>,
    resolved: RefCell<HashMap<String, Resolved>>,
    substitutions: RefCell<BTreeMap<String, String>>,
    faces: RefCell<HashMap<FaceKey, Option<FontInstance>>>,
    advances: RefCell<HashMap<(FaceKey, char), Option<f64>>>,
    cjk_any: OnceLock<Option<String>>,
}

impl FontSet {
    pub fn new(dirs: &[PathBuf], data: &[Vec<u8>]) -> FontSet {
        FontSet {
            data: Arc::new(FontData::new(dirs, data)),
            resolved: RefCell::default(),
            substitutions: RefCell::default(),
            faces: RefCell::default(),
            advances: RefCell::default(),
            cjk_any: OnceLock::new(),
        }
    }

    pub fn data(&self) -> Arc<FontData> {
        self.data.clone()
    }

    pub fn book(&self) -> &LazyHash<FontBook> {
        self.data.book()
    }

    pub fn font(&self, index: usize) -> Option<Font> {
        self.data.font(index)
    }

    /// The installed family that goes by `name`, with its proper spelling.
    fn installed(&self, name: &str) -> Option<String> {
        let book = self.book();
        let narrowed = narrow(name);
        let mut candidates = vec![name.trim().to_string(), narrowed.clone()];
        for (local, english) in ALIASES {
            if narrowed.eq_ignore_ascii_case(local) || narrowed.eq_ignore_ascii_case(english) {
                candidates.push(english.to_string());
                candidates.push(local.to_string());
            }
        }
        for c in candidates {
            let key = c.to_lowercase();
            if let Some(id) = book.select_family(&key).next() {
                return book.info(id).map(|i| i.family.clone());
            }
        }
        None
    }

    fn covers_japanese(&self, family: &str) -> bool {
        let book = self.book();
        book.select_family(&family.to_lowercase())
            .next()
            .and_then(|id| book.info(id))
            .is_some_and(|i| i.coverage.contains('あ' as u32) && i.coverage.contains('表' as u32))
    }

    /// Any installed family that can set Japanese, preferring ones made for it.
    fn any_cjk(&self) -> Option<String> {
        self.cjk_any
            .get_or_init(|| {
                let book = self.book();
                let mut best: Option<(u8, String)> = None;
                for (family, mut ids) in book.families() {
                    let Some(info) = ids.next().and_then(|id| book.info(id)) else {
                        continue;
                    };
                    if !(info.coverage.contains('あ' as u32) && info.coverage.contains('表' as u32))
                    {
                        continue;
                    }
                    let upper = family.to_uppercase();
                    let rank = if upper.ends_with(" JP") || upper.contains(" JP ") {
                        0
                    } else if upper.contains("SC")
                        || upper.contains("TC")
                        || upper.contains("KR")
                        || upper.contains("HK")
                    {
                        2
                    } else {
                        1
                    };
                    if best.as_ref().is_none_or(|(r, _)| rank < *r) {
                        best = Some((rank, family.to_string()));
                    }
                }
                best.map(|b| b.1)
            })
            .clone()
    }

    fn first_installed(&self, names: &[&str]) -> Option<String> {
        names.iter().find_map(|n| self.installed(n))
    }

    fn class_fallback(&self, class: Class) -> Option<String> {
        let chain: &[&[&str]] = match class {
            Class::Gothic => &[GOTHIC],
            Class::Mincho => &[MINCHO, GOTHIC],
            Class::Mono => &[MONO, GOTHIC],
        };
        chain
            .iter()
            .find_map(|names| self.first_installed(names))
            .or_else(|| self.any_cjk())
    }

    /// Maps a requested family to installed ones. The first entry is the face
    /// to use; the rest cover what it lacks (Japanese for a Latin face).
    pub fn resolve(&self, requested: &str) -> Resolved {
        if let Some(r) = self.resolved.borrow().get(requested) {
            return r.clone();
        }
        let class = class_of(&narrow(requested));
        let mut chain: Vec<String> = Vec::new();
        match self.installed(requested) {
            Some(f) => chain.push(f),
            None => {
                let substitute = self
                    .class_fallback(class)
                    .or_else(|| self.first_installed(LATIN))
                    .or_else(|| self.book().families().next().map(|(f, _)| f.to_string()));
                if let Some(s) = substitute {
                    self.substitutions
                        .borrow_mut()
                        .insert(requested.to_string(), s.clone());
                    chain.push(s);
                } else {
                    self.substitutions
                        .borrow_mut()
                        .insert(requested.to_string(), String::new());
                }
            }
        }
        if let Some(first) = chain.first()
            && !self.covers_japanese(first)
            && let Some(cjk) = self.class_fallback(class)
            && !chain.contains(&cjk)
        {
            chain.push(cjk);
        }
        let r = Resolved { chain };
        self.resolved
            .borrow_mut()
            .insert(requested.to_string(), r.clone());
        r
    }

    /// One line per requested font that had to be replaced.
    pub fn notes(&self) -> Vec<String> {
        self.substitutions
            .borrow()
            .iter()
            .map(|(asked, got)| {
                if got.is_empty() {
                    format!("font \"{asked}\" is not installed and no substitute was found")
                } else {
                    format!("font \"{asked}\" is not installed; used \"{got}\" instead")
                }
            })
            .collect()
    }

    fn face(&self, family: &str, bold: bool, italic: bool) -> Option<FontInstance> {
        let key = (family.to_lowercase(), bold, italic);
        if let Some(f) = self.faces.borrow().get(&key) {
            return f.clone();
        }
        let variant = FontVariant::new(
            if italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            if bold {
                FontWeight::BOLD
            } else {
                FontWeight::REGULAR
            },
            FontStretch::NORMAL,
        );
        let face = self
            .book()
            .select(&key.0, variant)
            .and_then(|id| self.font(id))
            .map(|f| f.instantiate(variant, Abs::pt(10.0), &FontVariations::default()));
        self.faces.borrow_mut().insert(key, face.clone());
        face
    }

    /// Advance of one character in ems, from the first face in the chain
    /// that has it; `None` when none does.
    fn glyph_advance(&self, chain: &[String], bold: bool, italic: bool, c: char) -> Option<f64> {
        for family in chain {
            let key = (family.to_lowercase(), bold, italic);
            if let Some(a) = self.advances.borrow().get(&(key.clone(), c)) {
                match a {
                    Some(a) => return Some(*a),
                    None => continue,
                }
            }
            let adv = self.face(family, bold, italic).and_then(|face| {
                let glyph = face.ttf().glyph_index(c)?;
                face.x_advance(glyph.0).map(|em| em.get())
            });
            self.advances.borrow_mut().insert((key, c), adv);
            if adv.is_some() {
                return adv;
            }
        }
        None
    }

    fn advance(&self, chain: &[String], bold: bool, italic: bool, c: char) -> f64 {
        // When nothing in the chain has the glyph Typst picks some other
        // font; guess its width the way mdxl-core does.
        self.glyph_advance(chain, bold, italic, c)
            .unwrap_or(if is_wide(c) { 1.0 } else { 0.55 })
    }

    /// True when every character of `text` has a glyph in the chain, i.e.
    /// [`FontSet::text_width`] is exact rather than a guess.
    pub fn covers(&self, chain: &[String], bold: bool, italic: bool, text: &str) -> bool {
        text.chars()
            .filter(|c| !is_zero_width(*c) && *c != '\n')
            .all(|c| self.glyph_advance(chain, bold, italic, c).is_some())
    }

    /// Width in points of the widest line of `text`, without kerning (cells
    /// are set without kerning for exactly this reason).
    pub fn text_width(
        &self,
        chain: &[String],
        bold: bool,
        italic: bool,
        size_pt: f64,
        text: &str,
    ) -> f64 {
        text.split('\n')
            .map(|line| {
                line.chars()
                    .filter(|c| !is_zero_width(*c))
                    .map(|c| self.advance(chain, bold, italic, c))
                    .sum::<f64>()
            })
            .fold(0.0, f64::max)
            * size_pt
    }
}

fn is_zero_width(c: char) -> bool {
    matches!(c as u32,
        0x200B..=0x200F | 0x2060..=0x2064 | 0xFE00..=0xFE0F | 0xFEFF | 0x0300..=0x036F | 0x3099 | 0x309A | 0xE0100..=0xE01EF)
        || c == '\r'
}

fn is_wide(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6)
}

fn load_dir(dir: &std::path::Path, out: &mut Vec<Font>, depth: u32) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            load_dir(&path, out, depth + 1);
            continue;
        }
        let is_font = path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "ttf" | "otf" | "ttc" | "otc"
            )
        });
        if is_font && let Ok(bytes) = std::fs::read(&path) {
            out.extend(Font::iter(Bytes::new(bytes)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_normalised_and_classified() {
        assert_eq!(narrow("ＭＳ Ｐゴシック"), "MS Pゴシック");
        assert_eq!(class_of("MS PMincho"), Class::Mincho);
        assert_eq!(class_of("游明朝"), Class::Mincho);
        assert_eq!(class_of("Yu Gothic"), Class::Gothic);
        assert_eq!(class_of("MS Gothic"), Class::Mono);
        assert_eq!(class_of("Consolas"), Class::Mono);
        assert_eq!(class_of("Noto Sans CJK JP"), Class::Gothic);
        assert_eq!(class_of("Times New Roman"), Class::Mincho);
    }

    #[test]
    fn a_missing_font_is_substituted_and_reported() {
        let fonts = FontSet::new(&[], &[]);
        if fonts.book().families().next().is_none() {
            return;
        }
        let r = fonts.resolve("No Such Font 12345");
        assert!(!r.chain.is_empty());
        let notes = fonts.notes();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("No Such Font 12345"));
        // Asking again neither changes the answer nor repeats the note.
        assert_eq!(fonts.resolve("No Such Font 12345"), r);
        assert_eq!(fonts.notes().len(), 1);
    }

    #[test]
    fn measuring_is_proportional_to_size() {
        let fonts = FontSet::new(&[], &[]);
        if fonts.book().families().next().is_none() {
            return;
        }
        let r = fonts.resolve("Yu Gothic");
        let a = fonts.text_width(&r.chain, false, false, 10.0, "abc 123");
        let b = fonts.text_width(&r.chain, false, false, 20.0, "abc 123");
        assert!(a > 0.0);
        assert!((b - 2.0 * a).abs() < 1e-9);
        let two = fonts.text_width(&r.chain, false, false, 10.0, "ab\nabcd");
        let one = fonts.text_width(&r.chain, false, false, 10.0, "abcd");
        assert!((two - one).abs() < 1e-9);
    }
}
