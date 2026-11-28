//! [`Book`] -> xlsx, through `rust_xlsxwriter`.
//!
//! Everything is read through the core's readers, so what Excel shows is
//! what mdxl shows: complete cell styles, pixel-exact column widths, the row
//! heights the layout engine arrived at, page setup, and objects rendered to
//! pictures.

mod raster;

use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use mdxl_core::cell::Input;
use mdxl_core::doc::{Object, ObjectKind};
use mdxl_core::page::Scale;
use mdxl_core::refs::{MAX_COL, MAX_ROW};
use mdxl_core::style::{CellStyle, Edge, HAlign, Line, VAlign};
use mdxl_core::{Book, Value};
use rust_xlsxwriter::{
    Color, DocProperties, Format, FormatAlign, FormatBorder, FormatDiagonalBorder, FormatUnderline,
    Formula, Image, Workbook, Worksheet,
};

use crate::marker::{self, Kind, Marker};
use crate::notes::Notes;
use crate::peek;
use crate::units;

/// SVG sources longer than this are not copied into the picture's alt text.
const MAX_SVG_IN_ALT: usize = 256 << 10;
/// Excel's limit for the text of one cell.
const MAX_TEXT: usize = 32_767;

/// Digit widths `rust_xlsxwriter` can base its column arithmetic on, with
/// the default column width that selects each.
const WRITER_MDW: [(u32, u32); 7] = [
    (6, 56),
    (7, 64),
    (8, 72),
    (9, 80),
    (11, 96),
    (12, 104),
    (13, 120),
];

fn err(e: rust_xlsxwriter::XlsxError) -> String {
    e.to_string()
}

fn rgb(hex: &str) -> Color {
    Color::RGB(u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0))
}

fn border(line: Line) -> FormatBorder {
    match line {
        Line::Hair => FormatBorder::Hair,
        Line::Thin => FormatBorder::Thin,
        Line::Dotted => FormatBorder::Dotted,
        Line::Dashed => FormatBorder::Dashed,
        Line::DashDot => FormatBorder::DashDot,
        Line::DashDotDot => FormatBorder::DashDotDot,
        Line::Medium => FormatBorder::Medium,
        Line::MediumDashed => FormatBorder::MediumDashed,
        Line::MediumDashDot => FormatBorder::MediumDashDot,
        Line::MediumDashDotDot => FormatBorder::MediumDashDotDot,
        Line::SlantDashDot => FormatBorder::SlantDashDot,
        Line::Thick => FormatBorder::Thick,
        Line::Double => FormatBorder::Double,
    }
}

/// A style as a map key. Styles never hold NaN, so equality is total.
struct StyleKey(CellStyle);

impl PartialEq for StyleKey {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}
impl Eq for StyleKey {}
impl Hash for StyleKey {
    fn hash<H: Hasher>(&self, h: &mut H) {
        let s = &self.0;
        (s.bold, s.italic, s.underline, s.strike).hash(h);
        s.font.hash(h);
        s.size.to_bits().hash(h);
        (&s.color, &s.fill, s.halign, s.valign).hash(h);
        (s.wrap, s.shrink, s.indent, s.rotate, s.vertical).hash(h);
        s.format.hash(h);
        (&s.top, &s.right, &s.bottom, &s.left).hash(h);
        (&s.diag_up, &s.diag_down, s.quote_prefix).hash(h);
    }
}

/// The font part of a format: name, size and the character set Excel uses to
/// pick a Japanese face.
fn font_format(font: &str, size: f64) -> Format {
    let mut f = Format::new().set_font_name(font).set_font_size(size);
    if units::is_japanese_font(font) {
        f = f.set_font_charset(128);
    }
    f
}

fn to_format(s: &CellStyle, notes: &mut Notes) -> Format {
    let mut f = font_format(&s.font, s.size);
    if s.bold {
        f = f.set_bold();
    }
    if s.italic {
        f = f.set_italic();
    }
    f = match s.underline {
        0 => f,
        2 => f.set_underline(FormatUnderline::Double),
        _ => f.set_underline(FormatUnderline::Single),
    };
    if s.strike {
        f = f.set_font_strikethrough();
    }
    if let Some(c) = &s.color {
        f = f.set_font_color(rgb(c));
    }
    if let Some(c) = &s.fill {
        f = f.set_background_color(rgb(c));
    }
    f = match s.halign {
        HAlign::General => f,
        HAlign::Left => f.set_align(FormatAlign::Left),
        HAlign::Center => f.set_align(FormatAlign::Center),
        HAlign::Right => f.set_align(FormatAlign::Right),
        HAlign::Justify => f.set_align(FormatAlign::Justify),
        HAlign::Fill => f.set_align(FormatAlign::Fill),
        HAlign::CenterAcross => f.set_align(FormatAlign::CenterAcross),
        HAlign::Distributed => f.set_align(FormatAlign::Distributed),
    };
    f = match s.valign {
        VAlign::Bottom => f,
        VAlign::Top => f.set_align(FormatAlign::Top),
        VAlign::Middle => f.set_align(FormatAlign::VerticalCenter),
        VAlign::Justify => f.set_align(FormatAlign::VerticalJustify),
        VAlign::Distributed => f.set_align(FormatAlign::VerticalDistributed),
    };
    if s.wrap {
        f = f.set_text_wrap();
    }
    if s.shrink {
        f = f.set_shrink();
    }
    if s.indent > 0 {
        f = f.set_indent(s.indent);
    }
    if s.vertical {
        // The writer's spelling of "stacked text".
        f = f.set_rotation(270);
    } else if s.rotate != 0 {
        f = f.set_rotation(s.rotate.clamp(-90, 90));
    }
    if s.format != "general" && !s.format.is_empty() {
        f = f.set_num_format(&s.format);
    }
    let edge = |e: &Option<Edge>| e.as_ref().map(|e| (border(e.line), rgb(&e.color)));
    if let Some((b, c)) = edge(&s.top) {
        f = f.set_border_top(b).set_border_top_color(c);
    }
    if let Some((b, c)) = edge(&s.right) {
        f = f.set_border_right(b).set_border_right_color(c);
    }
    if let Some((b, c)) = edge(&s.bottom) {
        f = f.set_border_bottom(b).set_border_bottom_color(c);
    }
    if let Some((b, c)) = edge(&s.left) {
        f = f.set_border_left(b).set_border_left_color(c);
    }
    // Excel has one diagonal line style per cell, shared by both directions.
    if let Some((b, c)) = edge(&s.diag_up).or_else(|| edge(&s.diag_down)) {
        if s.diag_up.is_some() && s.diag_down.is_some() && s.diag_up != s.diag_down {
            notes.add("cells with two different diagonal lines got the same line for both");
        }
        f = f
            .set_border_diagonal(b)
            .set_border_diagonal_color(c)
            .set_border_diagonal_type(match (s.diag_up.is_some(), s.diag_down.is_some()) {
                (true, true) => FormatDiagonalBorder::BorderUpDown,
                (true, false) => FormatDiagonalBorder::BorderUp,
                _ => FormatDiagonalBorder::BorderDown,
            });
    }
    if s.quote_prefix {
        f = f.set_quote_prefix();
    }
    f
}

/// Formats by style, built once each.
struct Formats {
    base: CellStyle,
    default: Format,
    cache: HashMap<StyleKey, Format>,
}

impl Formats {
    fn get(&mut self, style: &CellStyle, notes: &mut Notes) -> Format {
        if *style == self.base {
            return self.default.clone();
        }
        if let Some(f) = self.cache.get(&StyleKey(style.clone())) {
            return f.clone();
        }
        let f = to_format(style, notes);
        self.cache.insert(StyleKey(style.clone()), f.clone());
        f
    }
}

/// How pixel widths are written when the workbook's digit width is `mdw` but
/// the writer computes with `writer_mdw`.
struct Widths {
    mdw: u32,
    writer_mdw: u32,
}

impl Widths {
    /// The pixel value to hand the writer so that the stored character width
    /// reads back as `px` under the workbook's own digit width.
    fn encode(&self, px: f64) -> u32 {
        let target = px.round().max(0.0) as u32;
        if self.mdw == self.writer_mdw || target == 0 {
            return target;
        }
        let guess = (target as u64 * self.writer_mdw as u64 / self.mdw as u64) as u32;
        let reads = |p: u32| units::width_to_px(units::px_to_width(p, self.writer_mdw), self.mdw);
        (guess.saturating_sub(3)..=guess + 3)
            .min_by(|a, b| {
                (reads(*a) - target as f64)
                    .abs()
                    .total_cmp(&(reads(*b) - target as f64).abs())
            })
            .unwrap_or(guess)
            .max(1)
    }
}

fn result_text(v: Value) -> String {
    match v {
        Value::Empty => String::new(),
        Value::Number(n) => format!("{n}"),
        Value::Text(t) => t,
        Value::Bool(b) => (if b { "TRUE" } else { "FALSE" }).to_string(),
        Value::Error(e) => e,
    }
}

fn truncate_text(text: &str, notes: &mut Notes) -> String {
    if text.encode_utf16().count() <= MAX_TEXT {
        return text.to_string();
    }
    notes.add("text longer than 32,767 characters was cut to fit an Excel cell");
    let mut units = 0;
    text.chars()
        .take_while(|c| {
            units += c.len_utf16();
            units <= MAX_TEXT
        })
        .collect()
}

fn write_cell(
    ws: &mut Worksheet,
    book: &Book,
    si: u32,
    (row, col): (i32, i32),
    format: &Format,
    notes: &mut Notes,
) -> Result<(), String> {
    let (r, c) = ((row - 1) as u32, (col - 1) as u16);
    match book.input(si, row, col) {
        Input::Empty => ws.write_blank(r, c, format),
        Input::Number(n) => ws.write_number_with_format(r, c, n, format),
        Input::Bool(b) => ws.write_boolean_with_format(r, c, b, format),
        Input::Text(t) => ws.write_string_with_format(r, c, truncate_text(&t, notes), format),
        // Excel has no way to type an error constant, but a formula that is
        // only an error literal shows and behaves the same.
        Input::Error(e) => {
            ws.write_formula_with_format(r, c, Formula::new(format!("={e}")).set_result(e), format)
        }
        Input::Formula(f) => ws.write_formula_with_format(
            r,
            c,
            Formula::new(&f).set_result(result_text(book.value(si, row, col))),
            format,
        ),
    }
    .map(|_| ())
    .map_err(|e| format!("{}: {e}", mdxl_core::refs::cell_name(row, col)))
}

/// The style of cells in a column that have no record of their own.
fn band_probe_row(book: &Book, si: u32) -> i32 {
    let taken: BTreeSet<i32> = peek::rows(book, si).into_iter().collect();
    let mut row = MAX_ROW;
    while taken.contains(&row) && row > 1 {
        row -= 1;
    }
    row
}

fn set_page(ws: &mut Worksheet, book: &Book, si: u32, notes: &mut Notes) -> Result<(), String> {
    let doc = book.doc();
    let name = book.sheet_name(si);
    let Some(meta) = book.meta(si) else {
        return Ok(());
    };
    let page = meta.page.over(&doc.page);
    if let Some(p) = &page.paper {
        match p.code() {
            Some(code) => {
                ws.set_paper_size(code);
            }
            None => notes.add(format!(
                "{name}: the custom paper size {} cannot be written; Excel will use its default",
                p.name
            )),
        }
    }
    if page.landscape == Some(true) {
        ws.set_landscape();
    }
    if page.margin.is_some() || page.header_margin.is_some() || page.footer_margin.is_some() {
        let [top, right, bottom, left] = page.margin_mm();
        let inch = units::mm_to_inch;
        ws.set_margins(
            inch(left),
            inch(right),
            inch(top),
            inch(bottom),
            inch(page.header_margin.unwrap_or(7.62)),
            inch(page.footer_margin.unwrap_or(7.62)),
        );
    }
    for (code, header) in [(&page.header, true), (&page.footer, false)] {
        let Some(code) = code.as_ref().filter(|c| !c.is_empty()) else {
            continue;
        };
        if code.encode_utf16().count() > 255 {
            notes.add(format!(
                "{name}: a header or footer longer than 255 characters was left out"
            ));
        } else if header {
            ws.set_header(code);
        } else {
            ws.set_footer(code);
        }
    }
    match page.scale {
        Some(Scale::Percent(p)) => {
            ws.set_print_scale(p.round().clamp(10.0, 400.0) as u16);
        }
        Some(Scale::Fit { wide, tall }) => {
            ws.set_print_fit_to_pages(wide.min(32_767) as u16, tall.min(32_767) as u16);
        }
        None => {}
    }
    if page.center_h == Some(true) {
        ws.set_print_center_horizontally(true);
    }
    if page.center_v == Some(true) {
        ws.set_print_center_vertically(true);
    }
    if page.print_gridlines == Some(true) {
        ws.set_print_gridlines(true);
    }
    if page.print_headings == Some(true) {
        ws.set_print_headings(true);
    }
    if let Some(a) = meta.print_area {
        ws.set_print_area(
            (a.r1 - 1) as u32,
            (a.c1 - 1) as u16,
            (a.r2 - 1) as u32,
            (a.c2 - 1) as u16,
        )
        .map_err(err)?;
    }
    if let Some((a, b)) = meta.repeat_rows {
        ws.set_repeat_rows((a - 1).max(0) as u32, (b - 1).max(0) as u32)
            .map_err(err)?;
    }
    if let Some((a, b)) = meta.repeat_cols {
        ws.set_repeat_columns((a - 1).max(0) as u16, (b - 1).max(0) as u16)
            .map_err(err)?;
    }
    let rows: Vec<u32> = meta
        .row_breaks
        .iter()
        .filter(|b| (1..MAX_ROW).contains(*b))
        .map(|b| *b as u32)
        .collect();
    ws.set_page_breaks(&rows).map_err(err)?;
    let cols: Vec<u32> = meta
        .col_breaks
        .iter()
        .filter(|b| (1..MAX_COL).contains(*b))
        .map(|b| *b as u32)
        .collect();
    ws.set_vertical_page_breaks(&cols).map_err(err)?;
    Ok(())
}

/// A picture ready to be placed, with the description that lets the import
/// recover what it was.
struct Picture {
    bytes: Vec<u8>,
    size: (f64, f64),
    alt: String,
    marker: Marker,
    payload: String,
}

fn is_svg(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let head = head.trim_start_matches('\u{FEFF}').trim_start();
    head.starts_with("<svg")
        || (head.starts_with("<?xml") || head.starts_with("<!--")) && head.contains("<svg")
}

fn is_webp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

fn picture(book: &Book, si: u32, obj: &Object, notes: &mut Notes) -> Option<Picture> {
    let name = book.sheet_name(si);
    match &obj.kind {
        ObjectKind::Mermaid { code } => {
            let svg = match mdxl_core::mermaid::render(book, Some(si), code) {
                Ok(svg) => svg,
                Err(e) => {
                    notes.add(format!(
                        "{name}: a diagram could not be drawn ({e}) and was left out"
                    ));
                    return None;
                }
            };
            let natural = raster::svg_size(&svg)
                .or_else(|| mdxl_core::mermaid::svg_size(&svg))
                .unwrap_or((480.0, 320.0));
            let size = obj.size.unwrap_or(natural);
            let bytes = match raster::svg_to_png(&svg, size.0, size.1) {
                Ok(b) => b,
                Err(e) => {
                    notes.add(format!(
                        "{name}: a diagram could not be drawn ({e}) and was left out"
                    ));
                    return None;
                }
            };
            Some(Picture {
                bytes,
                size,
                alt: String::new(),
                marker: Marker::new(Kind::Mermaid),
                payload: code.clone(),
            })
        }
        ObjectKind::Image { alt, src, title } => {
            let Some(bytes) = book.assets.get(src) else {
                notes.add(format!(
                    "{name}: the picture {src} is not loaded and was left out"
                ));
                return None;
            };
            if title.is_some() {
                notes.add("picture titles are not carried over (the alt text is)");
            }
            let natural = mdxl_core::assets::image_size(bytes);
            let size = obj.size.or(natural).unwrap_or((320.0, 240.0));
            if is_svg(bytes) {
                let svg = String::from_utf8_lossy(bytes).into_owned();
                let png = match raster::svg_to_png(&svg, size.0, size.1) {
                    Ok(b) => b,
                    Err(e) => {
                        notes.add(format!(
                            "{name}: {src} could not be drawn ({e}) and was left out"
                        ));
                        return None;
                    }
                };
                let mut marker = Marker::new(Kind::Svg);
                marker.name = Some(src.clone());
                let payload = if svg.len() <= MAX_SVG_IN_ALT {
                    svg
                } else {
                    notes.add(format!(
                        "{name}: {src} is too large to travel inside the workbook; Excel keeps a picture of it only"
                    ));
                    marker = Marker::new(Kind::Image);
                    String::new()
                };
                return Some(Picture {
                    bytes: png,
                    size,
                    alt: alt.clone(),
                    marker,
                    payload,
                });
            }
            let bytes = if is_webp(bytes) {
                // Excel does not read WebP: draw it through an SVG wrapper.
                let (w, h) = natural.unwrap_or(size);
                let svg = format!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><image width="{w}" height="{h}" href="{}"/></svg>"#,
                    mdxl_core::assets::data_uri("x.webp", bytes)
                );
                match raster::svg_to_png(&svg, w / raster::SCALE, h / raster::SCALE) {
                    Ok(b) => {
                        notes.add(format!("{name}: {src} (WebP) was converted to PNG"));
                        b
                    }
                    Err(e) => {
                        notes.add(format!(
                            "{name}: {src} could not be converted ({e}) and was left out"
                        ));
                        return None;
                    }
                }
            } else {
                bytes.clone()
            };
            Some(Picture {
                bytes,
                size,
                alt: alt.clone(),
                marker: Marker::new(Kind::Image),
                payload: String::new(),
            })
        }
    }
}

fn write_objects(
    ws: &mut Worksheet,
    book: &Book,
    si: u32,
    notes: &mut Notes,
) -> Result<(), String> {
    let name = book.sheet_name(si);
    let sheet_id = book.sheet_id(si);
    // Objects without an anchor go below everything else, one under another.
    let (last_row, _) = book.visual_extent(si);
    let flow_row = last_row + 2;
    let mut flow_y = 0.0f64;
    let mut used: BTreeSet<(i32, i32, u32, u32)> = BTreeSet::new();
    for (_, _, obj) in book.doc().objects_of(sheet_id) {
        let Some(mut pic) = picture(book, si, obj, notes) else {
            continue;
        };
        if obj.size.is_none() {
            pic.marker.natural = Some(pic.size);
        }
        let (mut row, mut col, mut x, mut y) = match obj.at {
            Some((r, c)) => (
                r.clamp(1, MAX_ROW),
                c.clamp(1, MAX_COL),
                obj.offset.0.round().max(0.0) as u32,
                obj.offset.1.round().max(0.0) as u32,
            ),
            None => {
                let y = flow_y.round() as u32;
                flow_y += pic.size.1 + 12.0;
                pic.marker.flow = Some((flow_row, 1, 8, y as i32));
                (flow_row.min(MAX_ROW), 1, 8, y)
            }
        };
        // The writer keys pictures by anchor: a second one at the same spot
        // would replace the first. Reach the same position from a neighbour.
        if used.contains(&(row, col, x, y)) {
            let left = (col > 1).then(|| book.col_width(si, col - 1).round() as u32);
            let above = (row > 1).then(|| book.effective_row_height(si, row - 1).round() as u32);
            if let Some(w) = left.filter(|w| *w > 0) {
                col -= 1;
                x += w;
            } else if let Some(h) = above.filter(|h| *h > 0) {
                row -= 1;
                y += h;
            } else {
                x += 1;
            }
            if used.contains(&(row, col, x, y)) {
                notes.add(format!(
                    "{name}: more than two pictures share one position; only the last ones are kept"
                ));
            }
        }
        used.insert((row, col, x, y));

        let mut image = match Image::new_from_buffer(&pic.bytes) {
            Ok(i) => i,
            Err(e) => {
                notes.add(format!(
                    "{name}: a picture could not be read ({e}) and was left out"
                ));
                continue;
            }
        };
        let natural_w = image.width() * 96.0 / image.width_dpi();
        let natural_h = image.height() * 96.0 / image.height_dpi();
        if natural_w > 0.0 && natural_h > 0.0 {
            image = image
                .set_scale_width(pic.size.0 / natural_w)
                .set_scale_height(pic.size.1 / natural_h);
        }
        let descr = if pic.marker.kind == Kind::Image && pic.marker.is_bare() {
            pic.alt.clone()
        } else if pic.marker.kind == Kind::Image && pic.marker.flow.is_none() {
            // Only "drawn at its natural size", which the import sees anyway.
            pic.alt.clone()
        } else {
            marker::write(&pic.alt, &pic.marker, &pic.payload)
        };
        if !descr.is_empty() {
            image = image.set_alt_text(descr);
        }
        ws.insert_image_with_offset((row - 1) as u32, (col - 1) as u16, &image, x, y)
            .map_err(err)?;
    }
    Ok(())
}

fn write_sheet(
    ws: &mut Worksheet,
    book: &Book,
    si: u32,
    formats: &mut Formats,
    widths: &Widths,
    writer_default_col: u32,
    notes: &mut Notes,
) -> Result<(), String> {
    let name = book.sheet_name(si);
    ws.set_name(&name).map_err(err)?;
    // A formula with an empty result must not show the writer's default "0".
    ws.set_formula_result_default("");

    // --- Rows: what the layout engine shows, not just what was typed --------
    let default_row = book.default_row_height(si).round().max(1.0);
    let cells = peek::cells(book, si);
    let mut rows: BTreeSet<i32> = peek::rows(book, si).into_iter().collect();
    rows.extend(cells.iter().map(|c| c.0));
    // (row, height to write, hidden)
    let mut heights: Vec<(i32, Option<u32>, bool)> = Vec::new();
    let mut pinned = false;
    for r in &rows {
        if book.is_row_hidden(si, *r) {
            let stored = peek::stored_row_height(book, si, *r).map(|h| h.round().max(1.0) as u32);
            heights.push((*r, stored, true));
            continue;
        }
        let shown = book.effective_row_height(si, *r).round();
        if (shown - default_row).abs() > 0.004 {
            heights.push((*r, Some(shown.max(1.0) as u32), false));
        } else if (book.auto_row_height(si, *r).round() - default_row).abs() > 0.004 {
            // Held at the default height although its content asks for more.
            pinned = true;
            heights.push((*r, Some(default_row as u32), false));
        }
    }
    // The writer omits a height equal to the default. When a row has to be
    // held at exactly that height, make "the default" something else so that
    // every row is written with its height.
    let original = if pinned {
        default_row as u32 + 1
    } else {
        default_row as u32
    };
    ws.set_default_format(&formats.default, original, writer_default_col)
        .map_err(err)?;
    ws.set_default_row_height_pixels(default_row as u32);
    for (r, h, hidden) in heights {
        let row = (r - 1) as u32;
        if let Some(h) = h {
            ws.set_row_height_pixels(row, h).map_err(err)?;
        }
        if hidden {
            ws.set_row_hidden(row).map_err(err)?;
        }
    }

    // --- Columns ----------------------------------------------------------------
    let default_col = book.default_col_width(si).round().max(1.0);
    if default_col as u32 != writer_default_col {
        // Excel has no per-sheet default the writer can set: give every column the width.
        ws.set_column_range_width_pixels(0, (MAX_COL - 1) as u16, widths.encode(default_col))
            .map_err(err)?;
    }
    for (a, b) in peek::col_ranges(book, si) {
        let (a, b) = (a.clamp(1, MAX_COL), b.clamp(1, MAX_COL));
        let (first, last) = ((a - 1) as u16, (b - 1) as u16);
        if book.is_col_hidden(si, a) {
            if let Some(w) = peek::stored_col_width(book, si, a) {
                ws.set_column_range_width_pixels(first, last, widths.encode(w).max(1))
                    .map_err(err)?;
            }
            ws.set_column_range_hidden(first, last).map_err(err)?;
            continue;
        }
        let w = book.col_width(si, a);
        if (w.round() - default_col).abs() > 0.004 {
            ws.set_column_range_width_pixels(first, last, widths.encode(w).max(1))
                .map_err(err)?;
        }
    }

    // --- Whole-column and whole-row formats ---------------------------------
    let probe_row = band_probe_row(book, si);
    for (a, b) in peek::formatted_cols(book, si) {
        let style = book.style(si, probe_row, a);
        if style != formats.base {
            let f = formats.get(&style, notes);
            ws.set_column_range_format((a - 1) as u16, (b.min(MAX_COL) - 1) as u16, &f)
                .map_err(err)?;
        }
    }
    let cell_set: BTreeSet<(i32, i32)> = cells.iter().copied().collect();
    for r in peek::formatted_rows(book, si) {
        let mut col = MAX_COL;
        while cell_set.contains(&(r, col)) && col > 1 {
            col -= 1;
        }
        let style = book.style(si, r, col);
        if style != formats.base {
            let f = formats.get(&style, notes);
            ws.set_row_format((r - 1) as u32, &f).map_err(err)?;
        }
    }

    // --- Merges, then cells ---------------------------------------------------
    // Every cell of a merged range is written with its own format afterwards:
    // the range's outline is made of the borders of the cells along its edge.
    let mut todo: BTreeSet<(i32, i32)> = cell_set;
    for m in book.merges(si) {
        match ws.merge_range(
            (m.r1 - 1) as u32,
            (m.c1 - 1) as u16,
            (m.r2 - 1) as u32,
            (m.c2 - 1) as u16,
            "",
            &formats.default,
        ) {
            Ok(_) => {
                for r in m.r1..=m.r2 {
                    for c in m.c1..=m.c2 {
                        todo.insert((r, c));
                    }
                }
            }
            Err(e) => notes.add(format!("{name}: the merge {m} was left out ({e})")),
        }
    }
    let meta = book.meta(si);
    if let Some(m) = meta {
        todo.extend(m.features.patterns.keys().copied());
    }
    for (r, c) in todo {
        let style = book.style(si, r, c);
        let mut f = formats.get(&style, notes);
        if let Some(p) = meta.and_then(|m| m.features.patterns.get(&(r, c))) {
            f = crate::features::pattern_format(p, f);
        }
        write_cell(ws, book, si, (r, c), &f, notes)?;
    }

    // --- Sheet settings ---------------------------------------------------------
    let (frozen_rows, frozen_cols) = book.frozen(si);
    if frozen_rows > 0 || frozen_cols > 0 {
        ws.set_freeze_panes(
            frozen_rows.max(0) as u32,
            frozen_cols.clamp(0, MAX_COL - 1) as u16,
        )
        .map_err(err)?;
    }
    if meta.is_some_and(|m| m.page_break_preview) {
        ws.set_view_page_break_preview();
    }
    if !book.show_gridlines(si) {
        ws.set_screen_gridlines(false);
    }
    if let Some(c) = peek::tab_color(book, si) {
        ws.set_tab_color(rgb(&c));
    }
    if let Some(m) = meta {
        crate::features::export(ws, &m.features).map_err(err)?;
    }
    set_page(ws, book, si, notes)?;
    write_objects(ws, book, si, notes)?;
    Ok(())
}

pub fn export(book: &Book) -> Result<(Vec<u8>, Vec<String>), String> {
    let mut notes = Notes::default();
    let doc = book.doc();
    let base = book.default_style();
    let mut wb = Workbook::new();

    // Column widths are stored in digits of the default font. The writer
    // supports a fixed set of digit widths; for any other, widths are encoded
    // so that they still read back to the same pixels.
    let mdw = units::mdw(&base.font, base.size);
    let (writer_mdw, writer_default_col) = WRITER_MDW
        .iter()
        .copied()
        .find(|(m, _)| *m >= mdw)
        .unwrap_or(WRITER_MDW[WRITER_MDW.len() - 1]);
    let widths = Widths { mdw, writer_mdw };
    let default = font_format(&base.font, base.size);
    wb.set_default_format(
        &default,
        doc.default_row.round().max(1.0) as u32,
        writer_default_col,
    )
    .map_err(err)?;
    if let Some(title) = doc.title.as_ref().filter(|t| !t.is_empty()) {
        wb.set_properties(&DocProperties::new().set_title(title));
    }
    let mut formats = Formats {
        base,
        default,
        cache: HashMap::new(),
    };

    let count = book.sheet_count();
    let first_visible = (0..count)
        .find(|si| !book.is_sheet_hidden(*si))
        .unwrap_or(0);
    for si in 0..count {
        let ws = wb.add_worksheet();
        write_sheet(
            ws,
            book,
            si,
            &mut formats,
            &widths,
            writer_default_col,
            &mut notes,
        )
        .map_err(|e| format!("{}: {e}", book.sheet_name(si)))?;
        if si == first_visible {
            // Excel refuses a workbook whose active sheet is hidden.
            ws.set_active(true);
        } else if peek::very_hidden(book, si) {
            ws.set_very_hidden(true);
        } else if book.is_sheet_hidden(si) {
            ws.set_hidden(true);
        }
    }

    for (name, formula) in peek::names(book) {
        if let Err(e) = wb.define_name(&name, &format!("={formula}")) {
            notes.add(format!("name '{name}' was left out ({e})"));
        }
    }

    let bytes = wb.save_to_buffer().map_err(err)?;
    Ok((crate::features::rich_workbook(bytes, book)?, notes.finish()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widths_for_unsupported_digit_widths() {
        // Digit width 10 has no writer support; 11 is used and every pixel
        // width must still read back exactly.
        let w = Widths {
            mdw: 10,
            writer_mdw: 11,
        };
        for px in 1..=600 {
            let stored = units::px_to_width(w.encode(px as f64), 11);
            assert_eq!(units::width_to_px(stored, 10), px as f64, "{px}");
        }
        let same = Widths {
            mdw: 7,
            writer_mdw: 7,
        };
        assert_eq!(same.encode(18.4), 18);
    }

    #[test]
    fn long_text_is_cut_on_a_character() {
        let mut notes = Notes::default();
        let long = "あ".repeat(40_000);
        assert_eq!(truncate_text(&long, &mut notes).chars().count(), MAX_TEXT);
        assert_eq!(truncate_text("short", &mut notes), "short");
        assert_eq!(notes.finish().len(), 1);
    }

    #[test]
    fn picture_kinds() {
        assert!(is_svg(b"<svg xmlns='x'/>"));
        assert!(is_svg(b"<?xml version='1.0'?>\n<svg/>"));
        assert!(!is_svg(b"\x89PNG\r\n"));
        assert!(is_webp(b"RIFF\0\0\0\0WEBPVP8 "));
    }
}
