//! Assembling the whole document for Typst: prose, sheets, objects, page
//! setup, headers and footers, and the attached source.
//!
//! # How sheets meet the text flow
//!
//! * A sheet **owns its pages** when it has page settings of its own (paper,
//!   orientation, margins, header or footer), is fitted to a number of pages
//!   down, is centred vertically, or stands alone between page breaks. Such a
//!   sheet starts on a fresh page and is printed the way Excel prints a
//!   sheet; the text after it resumes on a new page. The heading that only
//!   names it is not printed: it becomes a PDF bookmark, the counterpart of
//!   Excel's sheet tab.
//! * Any other sheet is **inline**: it starts where the text is. If it fits
//!   on one page it is kept together (moving to the next page when the space
//!   left is too small); if it is longer it fills the rest of the page and
//!   continues on the following ones. Finding out how much room is left
//!   costs one extra layout pass per such sheet.

use std::collections::{HashMap, HashSet};

use mdxl_core::page::PageSetup;
use mdxl_core::{Block, Book, Object, Scale};
use typst::foundations::{NativeElement, Value};
use typst::introspection::{Introspector, MetadataElem};
use typst_layout::PagedDocument;

use crate::fonts::{FontSet, needs_cjk};
use crate::header::{self, Fields, Piece, Sections};
use crate::markdown::{self, MdHost};
use crate::shared::{Shared, object_label, object_size};
use crate::sheet::{SheetLayout, SheetRender};
use crate::typ::{MM, PX, lit, num, pt};
use crate::world::{MdxlWorld, Moment};
use crate::{PdfExport, PdfOptions};

/// Room kept free on a page so a block sized to fill it exactly is not
/// pushed to the next page by rounding.
const SLACK: f64 = 0.05;
/// Layout passes spent on finding where inline sheets start.
const MAX_PROBES: usize = 48;
const PROBE: &str = "mdxl-probe";

/// Definitions every generated document starts with.
const PREAMBLE: &str = r##"#let c(x, y, w, h, dx, dy, b) = place(top + left, dx: x * 1pt, dy: y * 1pt, box(width: w * 1pt, height: h * 1pt, clip: true, place(top + left, dx: dx * 1pt, dy: dy * 1pt, b)))
#let t(x, y, b) = place(top + left, dx: x * 1pt, dy: y * 1pt, b)
#let f(x, y, w, h, p) = place(top + left, dx: x * 1pt, dy: y * 1pt, rect(width: w * 1pt, height: h * 1pt, fill: p, stroke: none))
#let ln(st, ..p) = place(top + left, curve(stroke: st, ..p.pos().chunks(4).map(q => (curve.move((q.at(0) * 1pt, q.at(1) * 1pt)), curve.line((q.at(2) * 1pt, q.at(3) * 1pt)))).flatten()))
#let tl(w, b) = block(width: w * 1pt, align(left, b))
#let tr(w, b) = block(width: w * 1pt, align(right, b))
#let tc(w, b) = block(width: w * 1pt, align(center, b))
#let tw(w, h, a, b) = block(width: w * 1pt, height: h * 1pt, align(a, b))
#let rot(a, b) = context { let m = measure(b); rotate(a, reflow: true, box(width: m.width + 0.5pt, height: m.height, b)) }
#let vt(sp, ..cs) = stack(dir: ttb, spacing: sp * 1pt, ..cs.pos().map(c => box(width: 1em, height: 1em, align(center + horizon, c))))
#let vd(h, ..cs) = block(height: h * 1pt, stack(dir: ttb, spacing: 1fr, ..cs.pos().map(c => box(width: 1em, height: 1em, align(center + horizon, c)))))
#let sp(w, h, dx, dy, b) = block(width: 100%, height: (h + dy) * 1pt, breakable: false, {
  set text(top-edge: 0.88em, bottom-edge: -0.12em, kerning: false, ligatures: false, cjk-latin-spacing: none, hyphenate: false, overhang: false, fill: black, weight: "regular", style: "normal")
  set par(leading: 0.25em, spacing: 0.25em, justify: false, first-line-indent: 0pt, hanging-indent: 0pt)
  place(top + left, dx: dx * 1pt, dy: dy * 1pt, box(width: w * 1pt, height: h * 1pt, b))
})
#let mdxl-missing(w, h, label) = box(width: w, height: h, clip: true, stroke: 0.5pt + luma(150), fill: luma(245), inset: 4pt, align(center + horizon, text(size: 8pt, fill: luma(90), label)))
#let mdxl-fig(w, h, b) = layout(size => { let k = calc.min(1, size.width / w); block(width: w * k, height: h * k, breakable: false, b) })
#let mdxl-quote(b) = block(width: 100%, inset: (left: 1em, y: 0.3em), stroke: (left: 2pt + luma(190)), text(fill: luma(70), b))
#let mdxl-rule() = block(above: 1.2em, below: 1.2em, line(length: 100%, stroke: 0.5pt + luma(150)))
#let mdxl-check(done) = box(width: 0.85em, height: 0.85em, baseline: 0.1em, stroke: 0.6pt + luma(60), radius: 1.5pt, inset: 0pt, if done { place(center + horizon, curve(stroke: 1pt + luma(30), curve.move((0.18em, 0.45em)), curve.line((0.37em, 0.64em)), curve.line((0.68em, 0.2em)))) }) + h(0.35em)
#let mdxl-table(..a) = block(table(stroke: 0.5pt + luma(140), inset: (x: 6pt, y: 4pt), ..a))
#let mdxl-bookmark(level, b) = place(top + left, hide(heading(level: level, b)))
"##;

/// Which sheets own their pages and which headings turn into bookmarks.
pub(crate) struct Plan {
    owning: HashSet<u32>,
    /// Naming headings not printed as text: `(part, block)` to the sheet they name.
    quiet: HashMap<(usize, usize), u32>,
    /// Headings of hidden sheets, dropped altogether.
    dropped: HashSet<(usize, usize)>,
}

fn has_own_setup(page: &PageSetup) -> bool {
    page.paper.is_some()
        || page.landscape.is_some()
        || page.margin.is_some()
        || page.header.is_some()
        || page.footer.is_some()
        || page.header_margin.is_some()
        || page.footer_margin.is_some()
}

impl Plan {
    pub fn new(book: &Book, options: &PdfOptions) -> Plan {
        let doc = book.doc();
        let mut plan = Plan {
            owning: HashSet::new(),
            quiet: HashMap::new(),
            dropped: HashSet::new(),
        };
        for (pi, part) in doc.parts.iter().enumerate() {
            // Segments between page breaks.
            let mut start = 0;
            let n = part.blocks.len();
            for end in 0..=n {
                if end < n && !matches!(part.blocks[end], Block::PageBreak) {
                    continue;
                }
                plan.segment(book, options, pi, start, end);
                start = end + 1;
            }
        }
        plan
    }

    fn segment(&mut self, book: &Book, options: &PdfOptions, pi: usize, start: usize, end: usize) {
        let doc = book.doc();
        let blocks = &doc.parts[pi].blocks[start..end];
        let visible_tables: Vec<(usize, u32)> = blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match b {
                Block::Table { sheet_id } => {
                    let si = book.sheet_index(*sheet_id)?;
                    (!book.is_sheet_hidden(si)).then_some((start + i, *sheet_id))
                }
                _ => None,
            })
            .collect();
        let has_text = blocks.iter().any(|b| matches!(b, Block::Text(_)));
        let headings: Vec<usize> = blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| matches!(b, Block::Heading { .. }).then_some(start + i))
            .collect();

        for (i, b) in blocks.iter().enumerate() {
            let Block::Table { sheet_id } = b else {
                continue;
            };
            let bi = start + i;
            let Some(si) = book.sheet_index(*sheet_id) else {
                continue;
            };
            // The heading that names this sheet, when nothing but headings
            // stands between it and the table.
            let naming = doc.name_heading(*sheet_id).filter(|(hp, hb)| {
                *hp == pi
                    && *hb >= start
                    && doc.parts[pi].blocks[*hb + 1..bi]
                        .iter()
                        .all(|b| matches!(b, Block::Object(_)))
            });
            if book.is_sheet_hidden(si) {
                if let Some(h) = naming {
                    self.dropped.insert(h);
                }
                continue;
            }
            let own = book.meta(si).map(|m| m.page.clone()).unwrap_or_default();
            let effective = own.over(&doc.page);
            let alone = visible_tables.len() == 1
                && !has_text
                && headings.iter().all(|h| Some((pi, *h)) == naming);
            let owning = has_own_setup(&own)
                || matches!(effective.scale, Some(Scale::Fit { tall, .. }) if tall > 0)
                || effective.center_v == Some(true)
                || (alone && !options.sheet_headings);
            if owning {
                self.owning.insert(*sheet_id);
                if let Some(h) = naming
                    && !options.sheet_headings
                {
                    self.quiet.insert(h, *sheet_id);
                }
            }
        }
    }
}

struct Generator<'a> {
    sh: &'a Shared<'a>,
    plan: &'a Plan,
    now: Moment,
    body: String,
    /// The `#set page(..)` line in effect.
    page_line: Option<String>,
    doc_page_line: String,
    /// The next piece of flowing content must start on a new page.
    pending_break: bool,
    /// Space left on the page for each inline sheet probed so far.
    first_space: &'a [f64],
    probes: usize,
    probing_allowed: bool,
    /// A probe marker was written; nothing after it matters for this pass.
    stopped: bool,
    /// Source attachments, written together with the first content.
    attach: Option<String>,
    /// The document header or footer shows the sheet name.
    track_sheet: bool,
    doc_title: String,
}

/// Printable area of a page in points: `(width, height)`.
fn printable(page: &PageSetup) -> (f64, f64) {
    let (pw, ph) = page.paper_mm();
    let m = page.margin_mm();
    (
        ((pw - m[1] - m[3]) * MM).max(20.0),
        ((ph - m[0] - m[2]) * MM).max(20.0),
    )
}

struct Host<'a, 'b> {
    sh: &'a Shared<'b>,
}

impl MdHost for Host<'_, '_> {
    fn image(&mut self, src: &str, alt: &str) -> Option<String> {
        let picture = self.sh.asset_picture(src);
        match &picture {
            Ok(p) => Some(format!(
                "box(image({}, format: {}, width: {}))",
                lit(&format!("/{}", p.path)),
                lit(p.format),
                pt(p.natural.0 * PX)
            )),
            Err(e) => {
                // A remote or absent picture is not an error; say so once.
                if !src.contains("://") {
                    self.sh.note(e.clone());
                }
                let _ = alt;
                None
            }
        }
    }
}

impl<'a> Generator<'a> {
    fn page_line(&mut self, page: &PageSetup, sheet: Option<&str>) -> String {
        let (pw, ph) = page.paper_mm();
        let (pw, ph) = (pw.clamp(10.0, 5000.0) * MM, ph.clamp(10.0, 5000.0) * MM);
        let m = page.margin_mm();
        let (cw, ch) = printable(page);
        // Margins that leave nothing to print on are cut back.
        let left = (m[3] * MM).min(pw - 20.0).max(0.0);
        let top = (m[0] * MM).min(ph - 20.0).max(0.0);
        let right = (pw - left - cw).max(0.0);
        let bottom = (ph - top - ch).max(0.0);

        let date = format!("{}/{}/{}", self.now.year, self.now.month, self.now.day);
        let time = format!("{}:{:02}", self.now.hour, self.now.minute);
        let sheet_expr = match sheet {
            Some(name) => lit(name),
            None => "mdxl-here-sheet()".to_string(),
        };
        let title = self.doc_title.clone();
        let fields = Fields {
            sheet: &sheet_expr,
            title: &title,
            date: &date,
            time: &time,
        };
        let sh = self.sh;
        let mut font_of = |family: &str| sh.font_list(family);
        let mut marks: Vec<String> = Vec::new();
        let mut band = |code: &Option<String>, top_band: bool, margin: f64| {
            let Some(code) = code else { return };
            let sections: Sections = header::parse(code);
            for (runs, align) in [
                (&sections.left, "left"),
                (&sections.center, "center"),
                (&sections.right, "right"),
            ] {
                if runs.is_empty() {
                    continue;
                }
                let content = header::section_typst(runs, &fields, &mut font_of);
                let (anchor, dy) = if top_band {
                    ("top + left", margin * MM)
                } else {
                    ("bottom + left", -margin * MM)
                };
                marks.push(format!(
                    "place({anchor}, dx: {}, dy: {}, block(width: {}, align({align}, mdxl-hf({content}))))",
                    pt(left),
                    pt(dy),
                    pt(cw)
                ));
            }
        };
        // Excel's default: 0.3 inch from the paper edge.
        band(&page.header, true, page.header_margin.unwrap_or(7.62));
        band(&page.footer, false, page.footer_margin.unwrap_or(7.62));
        let background = if marks.is_empty() {
            "none".to_string()
        } else {
            format!("{{{}}}", marks.join(";"))
        };
        format!(
            "#set page(width: {}, height: {}, margin: (top: {}, right: {}, bottom: {}, left: {}), header: none, footer: none, background: {background})",
            pt(pw),
            pt(ph),
            pt(top),
            pt(right),
            pt(bottom),
            pt(left)
        )
    }

    fn write_attachments(&mut self) {
        if let Some(a) = self.attach.take() {
            self.body.push_str(&a);
        }
    }

    /// Gets the page ready for content that flows on document pages.
    fn begin_flow(&mut self) {
        if self.page_line.as_deref() != Some(self.doc_page_line.as_str()) {
            let line = self.doc_page_line.clone();
            self.body.push_str(&line);
            self.body.push('\n');
            self.page_line = Some(line);
        } else if self.pending_break {
            self.body.push_str("#pagebreak(weak: true)\n");
        }
        self.pending_break = false;
        self.write_attachments();
    }

    /// Starts a fresh page with a sheet's own setup.
    fn begin_owned(&mut self, line: String) {
        if self.page_line.as_deref() != Some(line.as_str()) {
            self.body.push_str(&line);
            self.body.push('\n');
            self.page_line = Some(line);
        } else {
            self.body.push_str("#pagebreak(weak: true)\n");
        }
        self.pending_break = false;
        self.write_attachments();
    }

    fn heading(&mut self, level: u8, text: &str) {
        self.begin_flow();
        let content = markdown::inline(text, &mut Host { sh: self.sh });
        self.body.push_str(&format!(
            "#heading(level: {}, {content})\n",
            level.clamp(1, 6)
        ));
    }

    fn prose(&mut self, md: &str) {
        let blocks = markdown::blocks(md, &mut Host { sh: self.sh });
        if blocks.is_empty() {
            return;
        }
        self.begin_flow();
        for b in blocks {
            self.body.push('#');
            self.body.push_str(&b);
            self.body.push('\n');
        }
    }

    /// An object that takes part in the text flow.
    fn flow_object(&mut self, owner: Option<u32>, obj: &Object, owned_page: bool) {
        if !owned_page {
            self.begin_flow();
        }
        let picture = self.sh.picture(owner, obj);
        let (w, h) = object_size(obj, &picture);
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let inner = match &picture {
            Ok(p) => format!(
                "image({}, format: {}, width: 100%, height: 100%, fit: \"contain\")",
                lit(&format!("/{}", p.path)),
                lit(p.format)
            ),
            Err(_) => format!("mdxl-missing(100%, 100%, {})", lit(&object_label(obj))),
        };
        self.body.push_str(&format!(
            "#mdxl-fig({}, {}, {inner})\n",
            pt(w * PX),
            pt(h * PX)
        ));
    }

    fn chunk(&mut self, code: &str, size: (f64, f64), shift: (f64, f64)) {
        self.body.push_str(&format!(
            "#sp({}, {}, {}, {}, {{\n{code}}})\n",
            num(size.0),
            num(size.1),
            num(shift.0),
            num(shift.1)
        ));
    }

    fn sheet(&mut self, si: u32, sheet_id: u32, bookmark: Option<(u8, String)>) {
        let book = self.sh.book;
        let doc = book.doc();
        let own = book.meta(si).map(|m| m.page.clone()).unwrap_or_default();
        let page = own.over(&doc.page);
        let name = book.sheet_name(si);
        let owning = self.plan.owning.contains(&sheet_id);
        let lay = SheetLayout::new(self.sh, si, &page);
        if lay.cols.is_empty() || lay.rows.is_empty() {
            return;
        }

        if owning {
            let (cw, ch) = printable(&page);
            let pages = lay.paginate(cw - SLACK, ch - SLACK, ch - SLACK);
            let line = self.page_line(&page, Some(&name));
            self.begin_owned(line);
            if let Some((level, text)) = bookmark {
                let content = markdown::inline(&text, &mut Host { sh: self.sh });
                self.body
                    .push_str(&format!("#mdxl-bookmark({level}, {content})\n"));
            }
            let render = SheetRender::new(self.sh, &lay, pages.scale);
            let k = PX * pages.scale;
            for (i, (c, r)) in pages.pages().into_iter().enumerate() {
                if i > 0 {
                    self.body.push_str("#pagebreak()\n");
                }
                let draw = render.page(&pages.cols[c], &pages.rows[r]);
                let (w, h) = (draw.width * k, draw.height * k);
                let dx = if lay.center.0 {
                    ((cw - w) / 2.0).max(0.0)
                } else {
                    0.0
                };
                let dy = if lay.center.1 {
                    ((ch - SLACK - h) / 2.0).max(0.0)
                } else {
                    0.0
                };
                self.chunk(&draw.code, (w, h), (dx, dy));
            }
            self.pending_break = true;
            return;
        }

        // Inline: on document pages, from where the text is.
        let (cw, ch) = printable(&doc.page);
        let full = lay.paginate(cw - SLACK, ch - SLACK, ch - SLACK);
        let pages = if full.rows.len() > 1 && self.probing_allowed {
            let index = self.probes;
            self.probes += 1;
            match self.first_space.get(index) {
                Some(space) => {
                    // Start here only if at least one row (with its titles) fits.
                    let k = PX * full.scale;
                    let first = &full.rows[0];
                    let need = (lay.head.1
                        + first.titles.iter().map(|t| t.size).sum::<f64>()
                        + first.body.first().map_or(0.0, |t| t.size))
                        * k;
                    if *space - SLACK >= need {
                        lay.paginate(cw - SLACK, *space - SLACK, ch - SLACK)
                    } else {
                        full
                    }
                }
                None => {
                    self.begin_flow();
                    self.body.push_str(&format!(
                        "#block(height: 0pt, breakable: false, metadata({}))\n",
                        lit(PROBE)
                    ));
                    self.stopped = true;
                    return;
                }
            }
        } else {
            full
        };
        self.begin_flow();
        if self.track_sheet {
            self.body.push_str(&format!(
                "#metadata({0})<mdxl-sheet-mark>#mdxl-sheet.update({0})\n",
                lit(&name)
            ));
        }
        let render = SheetRender::new(self.sh, &lay, pages.scale);
        let k = PX * pages.scale;
        for (i, (c, r)) in pages.pages().into_iter().enumerate() {
            if i > 0 {
                self.body.push_str("#pagebreak()\n");
            }
            let draw = render.page(&pages.cols[c], &pages.rows[r]);
            let (w, h) = (draw.width * k, draw.height * k);
            let dx = if lay.center.0 {
                ((cw - w) / 2.0).max(0.0)
            } else {
                0.0
            };
            self.chunk(&draw.code, (w, h), (dx, 0.0));
        }
    }

    fn run(&mut self) {
        let book = self.sh.book;
        let doc = book.doc();
        // The sheet whose pages the generator is on, for objects that flow
        // right after it.
        let mut on_owned: Option<u32> = None;
        for (pi, part) in doc.parts.iter().enumerate() {
            if pi > 0 {
                self.body.push_str("#pagebreak(weak: true)\n");
            }
            for (bi, block) in part.blocks.iter().enumerate() {
                if self.stopped {
                    return;
                }
                match block {
                    Block::Heading { level, text } => {
                        if self.plan.dropped.contains(&(pi, bi))
                            || self.plan.quiet.contains_key(&(pi, bi))
                        {
                            continue;
                        }
                        on_owned = None;
                        self.heading(*level, text);
                    }
                    Block::Text(t) => {
                        on_owned = None;
                        self.prose(t);
                    }
                    Block::PageBreak => {
                        self.body.push_str("#pagebreak(weak: true)\n");
                    }
                    Block::Table { sheet_id } => {
                        let Some(si) = book.sheet_index(*sheet_id) else {
                            continue;
                        };
                        if book.is_sheet_hidden(si) {
                            continue;
                        }
                        let bookmark = self
                            .plan
                            .quiet
                            .iter()
                            .find(|(_, id)| **id == *sheet_id)
                            .and_then(|((hp, hb), _)| match &doc.parts[*hp].blocks[*hb] {
                                Block::Heading { level, text } => Some((*level, text.clone())),
                                _ => None,
                            });
                        on_owned = self.plan.owning.contains(sheet_id).then_some(*sheet_id);
                        self.sheet(si, *sheet_id, bookmark);
                    }
                    Block::Object(obj) => {
                        let owner = doc.owner_of(pi, bi);
                        let owner_si = owner.and_then(|id| book.sheet_index(id));
                        match owner_si {
                            Some(si) if book.is_sheet_hidden(si) => continue,
                            // Anchored objects are drawn with their sheet.
                            Some(_) if obj.at.is_some() => continue,
                            _ => {}
                        }
                        let stays = on_owned.is_some() && on_owned == owner;
                        if !stays {
                            on_owned = None;
                        }
                        self.flow_object(owner_si, obj, stays);
                    }
                }
            }
        }
    }
}

/// The source generated for one layout pass.
pub(crate) struct Generated {
    pub source: String,
    /// The pass only serves to locate an inline sheet.
    pub probing: bool,
}

fn uses_sheet_name(page: &PageSetup) -> bool {
    [&page.header, &page.footer]
        .into_iter()
        .flatten()
        .any(|code| {
            let s = header::parse(code);
            s.left
                .iter()
                .chain(&s.center)
                .chain(&s.right)
                .any(|r| r.piece == Piece::Sheet)
        })
}

pub(crate) fn generate(
    sh: &Shared,
    plan: &Plan,
    now: Moment,
    first_space: &[f64],
    probing_allowed: bool,
    attach: Option<String>,
) -> Generated {
    let book = sh.book;
    let doc = book.doc();
    let title = doc.title.clone().unwrap_or_default();
    let mut generator = Generator {
        sh,
        plan,
        now,
        body: String::new(),
        page_line: None,
        doc_page_line: String::new(),
        pending_break: false,
        first_space,
        probes: 0,
        probing_allowed,
        stopped: false,
        attach,
        track_sheet: uses_sheet_name(&doc.page),
        doc_title: title.clone(),
    };
    generator.doc_page_line = generator.page_line(&doc.page, None);
    generator.run();
    if !generator.stopped {
        // A document without content still carries its source.
        if generator.attach.is_some() {
            generator.begin_flow();
        }
    }
    let probing = generator.stopped;

    let japanese = doc.parts.iter().any(|p| {
        p.blocks.iter().any(|b| match b {
            Block::Heading { text, .. } | Block::Text(text) => needs_cjk(text),
            _ => false,
        })
    }) || book.sheet_names().iter().any(|n| needs_cjk(n))
        || needs_cjk(&title);
    let lang = if japanese { "ja" } else { "en" };
    let size = doc.font_size.clamp(4.0, 72.0);
    let base = sh.base_font_list();

    let mut source = String::with_capacity(generator.body.len() + 4096);
    source.push_str(PREAMBLE);
    source.push_str(&sh.styles.borrow().definitions());
    source.push_str(&format!(
        "#let mdxl-hf(b) = {{ set text(font: {base}, size: {size}pt, top-edge: 0.88em, bottom-edge: -0.12em, fill: black, weight: \"regular\", style: \"normal\"); set par(leading: 0.3em, justify: false); b }}\n",
        size = num(size)
    ));
    source.push_str(&format!(
        "#let mdxl-code(b) = if type(b) == str {{ raw(b) }} else {{ text(font: (\"DejaVu Sans Mono\",) + {base}, b) }}\n"
    ));
    source.push_str(&format!(
        "#let mdxl-sheet = state(\"mdxl-sheet\", {})\n#let mdxl-here-sheet() = context {{ let p = here().page(); let m = query(<mdxl-sheet-mark>).filter(x => x.location().page() == p); if m.len() > 0 {{ m.first().value }} else {{ mdxl-sheet.get() }} }}\n",
        lit(&title)
    ));
    if !title.is_empty() {
        source.push_str(&format!("#set document(title: {})\n", lit(&title)));
    }
    source.push_str(&format!(
        "#set text(font: {base}, size: {}pt, lang: \"{lang}\", fill: black)\n",
        num(size)
    ));
    source.push_str(
        "#set par(leading: 0.85em, spacing: 1.3em, justify: false)\n\
         #show heading: set block(above: 1.5em, below: 0.9em)\n\
         #show heading.where(level: 1): set text(size: 1.45em)\n\
         #show heading.where(level: 2): set text(size: 1.25em)\n\
         #show heading.where(level: 3): set text(size: 1.1em)\n\
         #show link: it => underline(text(fill: rgb(\"#0b57d0\"), it))\n\
         #set list(indent: 0.6em, body-indent: 0.6em)\n\
         #set enum(indent: 0.6em, body-indent: 0.6em)\n",
    );
    source.push_str(&format!(
        "#show raw: set text(font: (\"DejaVu Sans Mono\",) + {base}, size: 0.9em)\n\
         #show raw.where(block: true): it => block(width: 100%, fill: luma(245), inset: 8pt, radius: 3pt, it)\n\
         #show raw.where(block: false): it => box(fill: luma(240), inset: (x: 3pt, y: 0pt), outset: (y: 3pt), radius: 2pt, it)\n"
    ));
    source.push_str(&generator.body);
    Generated { source, probing }
}

/// Where the probe marker landed: points left below it on its page.
fn probe_space(document: &PagedDocument, page: &PageSetup) -> Option<f64> {
    let introspector = document.introspector();
    for elem in introspector.query(&MetadataElem::ELEM.select()) {
        let Some(meta) = elem.to_packed::<MetadataElem>() else {
            continue;
        };
        if meta.value != Value::Str(PROBE.into()) {
            continue;
        }
        let position = introspector.position(elem.location()?)?;
        let (_, ph) = page.paper_mm();
        let m = page.margin_mm();
        let (_, ch) = printable(page);
        let top = (m[0] * MM).min(ph * MM - 20.0).max(0.0);
        return Some(top + ch - position.point.y.to_pt());
    }
    None
}

fn attachments(book: &Book, sh: &Shared) -> String {
    let files = crate::embed::source_files(book);
    let mut calls = Vec::new();
    for file in files {
        calls.push(format!(
            "pdf.attach({}, mime-type: {}, description: {})",
            lit(&format!("/{}", file.path)),
            lit(file.mime),
            lit(&file.description)
        ));
        sh.files.borrow_mut().add_exact(&file.path, file.bytes);
    }
    format!("#place(top + left, {{{}}})\n", calls.join(";"))
}

/// Paths of pictures named on the source lines the diagnostics point at.
fn broken_pictures(diagnostics: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (message, line) in diagnostics {
        let lower = message.to_lowercase();
        if !(lower.contains("image")
            || lower.contains("svg")
            || lower.contains("decode")
            || lower.contains("xml")
            || lower.contains("png")
            || lower.contains("jpeg")
            || lower.contains("gif")
            || lower.contains("webp"))
        {
            continue;
        }
        let mut rest = line.as_str();
        while let Some(i) = rest.find("image(\"/") {
            let tail = &rest[i + 8..];
            match tail.find('"') {
                Some(end) => {
                    out.push(tail[..end].to_string());
                    rest = &tail[end..];
                }
                None => break,
            }
        }
    }
    out
}

pub(crate) fn export(book: &Book, options: &PdfOptions) -> Result<PdfExport, String> {
    let fonts = FontSet::new(&options.font_dirs, &options.fonts);
    let now = options.now.unwrap_or_else(Moment::now);
    let plan = Plan::new(book, options);
    let title = book.doc().title.clone();
    let mut broken: HashSet<String> = HashSet::new();

    // Each round either finishes or learns of a picture Typst cannot load
    // and tries again with a placeholder in its place.
    for _ in 0..12 {
        let mut first_space: Vec<f64> = Vec::new();
        loop {
            let sh = Shared::new(book, &fonts, broken.clone());
            let attach = options.embed_source.then(|| attachments(book, &sh));
            let probing_allowed = first_space.len() < MAX_PROBES;
            let generated = generate(&sh, &plan, now, &first_space, probing_allowed, attach);
            if let Some(path) = &options.debug_source {
                let _ = std::fs::write(path, &generated.source);
            }
            let files = sh.files.borrow().list.clone();
            let world = MdxlWorld::new(fonts.data(), generated.source, &files, now)?;
            let document = match world.compile() {
                Ok(d) => d,
                Err(diagnostics) => {
                    let found = broken_pictures(&diagnostics);
                    let before = broken.len();
                    broken.extend(found);
                    if broken.len() > before {
                        break;
                    }
                    let text: Vec<String> = diagnostics
                        .iter()
                        .take(4)
                        .map(|(m, l)| {
                            let line: String = l.chars().take(120).collect();
                            format!("{m} [{line}]")
                        })
                        .collect();
                    return Err(format!("typesetting failed: {}", text.join("; ")));
                }
            };
            if generated.probing {
                let (_, ch) = printable(&book.doc().page);
                first_space.push(probe_space(&document, &book.doc().page).unwrap_or(ch));
                continue;
            }
            let pdf = world.export(&document, title.as_deref())?;
            let mut notes = fonts.notes();
            notes.extend(sh.notes());
            return Ok(PdfExport {
                pdf,
                notes,
                pages: document.pages().len(),
            });
        }
    }
    Err("typesetting failed: too many pictures could not be loaded".into())
}
