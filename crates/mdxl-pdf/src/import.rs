//! Recover the attached workbook or reconstruct the text and rulings in page coordinates.
use std::collections::{BTreeMap, HashMap, HashSet};

use hayro_interpret::font::Glyph;
use hayro_interpret::hayro_cmap::BfString;
use hayro_interpret::hayro_syntax::Pdf;
use hayro_interpret::hayro_syntax::object::{Array, Dict, Stream, String as PdfString};
use hayro_interpret::{
    BlendMode, ClipPath, Context, Device, GlyphDrawMode, Image, InterpreterCache,
    InterpreterSettings, Paint, PathDrawMode, SoftMask, TransformExt, interpret_page,
};
use kurbo::{Affine, BezPath, PathEl, Point, Rect};
use mdxl_core::spec::{BookSpec, CellSpec, ObjectSpec, SheetSpec};
use mdxl_core::{Book, CellStyle, Edge, Input, Line, ObjectKind};

const PX_PER_PT: f64 = 96.0 / 72.0;

fn attached_source(pdf: &Pdf) -> Result<Option<Book>, String> {
    let xref = pdf.xref();
    let root: Option<Dict> = xref.get(xref.root_id());
    let tree = root
        .and_then(|d| d.get::<Dict>("Names"))
        .and_then(|d| d.get::<Dict>("EmbeddedFiles"));
    let mut stack: Vec<_> = tree.into_iter().collect();
    let mut seen = HashSet::new();
    let mut files = HashMap::new();
    let mut total = 0usize;
    while let Some(node) = stack.pop() {
        if let Some(id) = node.obj_id()
            && !seen.insert(id)
        {
            continue;
        }
        if seen.len() + stack.len() > 10000 {
            return Err("too many attachment entries".into());
        }
        if let Some(kids) = node.get::<Array>("Kids") {
            stack.extend(kids.iter::<Dict>());
        }
        let Some(names) = node.get::<Array>("Names") else {
            continue;
        };
        let mut pairs = names.flex_iter();
        while let Some(key) = pairs.next::<PdfString>() {
            let Some(spec) = pairs.next::<Dict>() else {
                break;
            };
            // Typst writes ASCII file names in /F and Unicode display names in /UF.
            let key = spec.get::<PdfString>("F").unwrap_or(key);
            let name = String::from_utf8_lossy(key.as_bytes());
            if !name.starts_with("mdxl/") {
                continue;
            }
            let stream = spec
                .get::<Dict>("EF")
                .and_then(|ef| ef.get::<Stream>("F"))
                .ok_or("missing mdxl attachment stream")?;
            let bytes = stream
                .decoded()
                .map_err(|_| "invalid mdxl attachment stream")?;
            total = total.saturating_add(bytes.len());
            if total > 512 << 20 || files.len() >= 10000 {
                return Err("embedded workbook is too large".into());
            }
            files.insert(name.into_owned(), bytes.into_owned());
        }
    }
    crate::embed::rebuild(&files).transpose()
}

#[derive(Default)]
struct PageContent {
    glyphs: Vec<(Point, String)>,
    horizontal: Vec<(f64, f64, f64)>,
    vertical: Vec<(f64, f64, f64)>,
    has_image: bool,
}

impl PageContent {
    fn line(&mut self, a: Point, b: Point) {
        if (a.x - b.x).abs() < 0.6 && (a.y - b.y).abs() > 5.0 {
            self.vertical.push((a.x, a.y.min(b.y), a.y.max(b.y)));
        }
        if (a.y - b.y).abs() < 0.6 && (a.x - b.x).abs() > 5.0 {
            self.horizontal.push((a.y, a.x.min(b.x), a.x.max(b.x)));
        }
    }
}

impl<'a> Device<'a> for PageContent {
    fn set_soft_mask(&mut self, _: Option<SoftMask<'a>>) {}
    fn set_blend_mode(&mut self, _: BlendMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn pop_clip_path(&mut self) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn pop_transparency_group(&mut self) {}
    fn draw_image(&mut self, _: Image<'a, '_>, _: Affine) {
        self.has_image = true;
    }
    fn draw_glyph(
        &mut self,
        glyph: &Glyph<'a>,
        transform: Affine,
        glyph_transform: Affine,
        _: &Paint<'a>,
        _: &GlyphDrawMode,
    ) {
        let Some(unicode) = glyph.as_unicode() else {
            return;
        };
        let text = match unicode {
            BfString::Char(c) => c.to_string(),
            BfString::String(s) => s,
        };
        let p = transform * glyph_transform * Point::ORIGIN;
        if p.x.is_finite() && p.y.is_finite() && self.glyphs.last() != Some(&(p, text.clone())) {
            self.glyphs.push((p, text));
        }
    }
    fn draw_path(&mut self, path: &BezPath, transform: Affine, _: &Paint<'a>, mode: &PathDrawMode) {
        let path = transform * path.clone();
        if matches!(mode, PathDrawMode::Fill(_)) {
            use kurbo::Shape;
            let b = path.bounding_box();
            if b.width() > 2.0 && b.height() > 2.0 {
                return;
            }
        }
        let mut start = Point::ORIGIN;
        let mut last = start;
        for element in path.elements() {
            match *element {
                PathEl::MoveTo(p) => {
                    start = p;
                    last = p;
                }
                PathEl::LineTo(p) => {
                    self.line(last, p);
                    last = p;
                }
                PathEl::ClosePath => {
                    self.line(last, start);
                    last = start;
                }
                PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => last = p,
            }
        }
    }
}

fn coalesce(mut v: Vec<f64>, tolerance: f64) -> Vec<f64> {
    v.retain(|v| v.is_finite());
    v.sort_by(f64::total_cmp);
    v.dedup_by(|b, a| (*b - *a).abs() < tolerance);
    v
}

fn ruled_axis(lines: &[(f64, f64, f64)]) -> Vec<f64> {
    coalesce(lines.iter().map(|l| l.0).collect(), 1.5)
}

fn band(edges: &[f64], coord: f64) -> i32 {
    edges
        .partition_point(|&e| e <= coord + 0.25)
        .clamp(1, edges.len().saturating_sub(1).max(1)) as i32
}

fn covered(lines: &[(f64, f64, f64)], pos: f64, middle: f64) -> Option<Edge> {
    lines
        .iter()
        .any(|&(v, start, end)| (v - pos).abs() < 1.5 && start <= middle && end >= middle)
        .then(|| Edge::new(Line::Thin, "#000000"))
}

fn sheet(mut page: PageContent, index: usize) -> SheetSpec {
    let mut spec = SheetSpec {
        name: format!("Page {index}"),
        ..Default::default()
    };
    let xs = ruled_axis(&page.vertical);
    let ys = ruled_axis(&page.horizontal);
    let ruled = xs.len() >= 2 && ys.len() >= 2 && xs.len().saturating_mul(ys.len()) <= 100_000;
    let baselines = coalesce(page.glyphs.iter().map(|(p, _)| p.y).collect(), 2.0);
    let row = |y: f64| baselines.partition_point(|&v| v < y - 1.99) as i32 + 1;
    page.glyphs
        .sort_by(|(a, _), (b, _)| row(a.y).cmp(&row(b.y)).then(a.x.total_cmp(&b.x)));
    let mut values = BTreeMap::<(i32, i32), String>::new();
    let mut last = None;
    let mut col = 1;
    for (p, text) in page.glyphs {
        let r = row(p.y);
        if let Some((prev, x)) = last {
            if prev != r {
                col = 1;
            } else if p.x - x > 18.0 {
                col += 1;
            }
        }
        last = Some((r, p.x));
        let key = if ruled {
            (band(&ys, p.y - 1.0), band(&xs, p.x))
        } else {
            (r, col)
        };
        values.entry(key).or_default().push_str(&text);
    }
    if ruled {
        for (c, pair) in xs.windows(2).enumerate() {
            spec.col_widths
                .push((c as i32 + 1, c as i32 + 1, (pair[1] - pair[0]) * PX_PER_PT));
        }
        for (r, y) in ys.windows(2).enumerate() {
            spec.row_heights
                .push((r as i32 + 1, r as i32 + 1, (y[1] - y[0]) * PX_PER_PT));
            for (c, x) in xs.windows(2).enumerate() {
                let (row, col) = (r as i32 + 1, c as i32 + 1);
                let mid_x = (x[0] + x[1]) / 2.0;
                let mid_y = (y[0] + y[1]) / 2.0;
                let style = CellStyle {
                    top: covered(&page.horizontal, y[0], mid_x),
                    bottom: covered(&page.horizontal, y[1], mid_x),
                    left: covered(&page.vertical, x[0], mid_y),
                    right: covered(&page.vertical, x[1], mid_y),
                    ..Default::default()
                };
                let input = values
                    .remove(&(row, col))
                    .map(Input::Text)
                    .unwrap_or(Input::Empty);
                spec.cells.push(CellSpec {
                    row,
                    col,
                    input,
                    style: Some(style),
                });
            }
        }
    } else {
        spec.cells = values
            .into_iter()
            .map(|((row, col), v)| CellSpec {
                row,
                col,
                input: Input::Text(v),
                style: None,
            })
            .collect();
    }
    spec
}

/// Reads a PDF. Embedded mdxl workbooks retain formulas. Other PDFs use the
/// positions of text and rulings. Image-only pages remain visible as pictures.
pub fn import_pdf(bytes: &[u8]) -> Result<Book, String> {
    let pdf = Pdf::new(bytes.to_vec()).map_err(|e| format!("cannot open PDF: {e:?}"))?;
    if let Some(book) = attached_source(&pdf)? {
        return Ok(book);
    }
    let mut book = BookSpec {
        page_breaks: true,
        ..Default::default()
    };
    let cache = InterpreterCache::new();
    for (i, page) in pdf.pages().iter().enumerate() {
        let (w, h) = page.render_dimensions();
        let settings = InterpreterSettings::default();
        let mut ctx = Context::new(
            page.initial_transform(true).to_kurbo(),
            Rect::new(0., 0., w.into(), h.into()),
            &cache,
            page.xref(),
            settings.clone(),
        );
        let mut content = PageContent::default();
        interpret_page(page, &mut ctx, &mut content);
        let scan = content.has_image && content.glyphs.is_empty();
        let mut sheet = sheet(content, i + 1);
        if scan {
            let src = format!("image/page-{}.svg", i + 1);
            let svg = hayro_svg::convert(
                page,
                &hayro_svg::RenderCache::new(),
                &settings,
                &Default::default(),
            );
            book.assets.insert(src.clone(), svg.into_bytes());
            sheet.objects.push(ObjectSpec {
                kind: ObjectKind::Image {
                    alt: sheet.name.clone(),
                    src,
                    title: None,
                },
                at: Some((1, 1)),
                offset: (0., 0.),
                size: Some((f64::from(w) * PX_PER_PT, f64::from(h) * PX_PER_PT)),
            });
        }
        book.sheets.push(sheet);
    }
    if book.sheets.is_empty() {
        return Err("PDF has no readable pages".into());
    }
    Book::from_spec(book)
}

#[cfg(all(test, feature = "export"))]
mod tests {
    use super::*;
    use crate::{PdfOptions, export_pdf};

    #[test]
    fn attached_pdf_restores_formulas_and_notes_and_plain_pdf_recovers_printed_text() {
        let mut book =
            Book::from_markdown("| Item | Total |\n|---|---|\n| bolts | `=3*14` |").unwrap();
        book.set_note(0, 2, 1, "Private note".into()).unwrap();
        let bytes = export_pdf(&book, &PdfOptions::default()).unwrap();
        let restored = import_pdf(&bytes).unwrap();
        assert!(restored.is_formula(0, 2, 2));
        assert_eq!(restored.display(0, 2, 2), "42");
        assert_eq!(
            restored.meta(0).unwrap().features.notes[&(2, 1)].text,
            "Private note"
        );

        let options = PdfOptions {
            embed_source: false,
            ..Default::default()
        };
        let pages = import_pdf(&export_pdf(&book, &options).unwrap()).unwrap();
        assert_eq!(pages.sheet_count(), 1);
        assert_eq!(pages.sheet_name(0), "Page 1");
        let text = pages.to_markdown();
        assert!(text.contains("bolts") && text.contains("42"), "{text}");
        assert!(!text.contains("Private note"));
    }
}
