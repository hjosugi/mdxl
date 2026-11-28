//! Markdown prose to Typst.
//!
//! The output is Typst *code*, not markup: text travels as string literals
//! (`par({"a ";strong("b")})`), so nothing a document says can be read as
//! Typst syntax and there is no markup escaping to get wrong.

use std::collections::HashMap;

use pulldown_cmark::{Alignment, CodeBlockKind, Event, Options, Parser, Tag, TagEnd};

use crate::typ::{lit, seq};

/// What the converter needs from its surroundings.
pub(crate) trait MdHost {
    /// A Typst expression drawing the image at `src` inline, when it is available.
    fn image(&mut self, src: &str, alt: &str) -> Option<String>;
}

/// A host without images.
#[cfg(test)]
pub(crate) struct NoImages;

#[cfg(test)]
impl MdHost for NoImages {
    fn image(&mut self, _: &str, _: &str) -> Option<String> {
        None
    }
}

enum Kind {
    Root,
    Paragraph,
    Heading(u8),
    Quote,
    List {
        start: Option<u64>,
        items: Vec<String>,
    },
    Item,
    /// An inline wrapper: `name(<content>)`.
    Wrap(&'static str),
    /// The same, opened by an inline HTML tag.
    HtmlWrap(&'static str, &'static str),
    Link(Option<String>),
    Image {
        src: String,
        alt: String,
    },
    Table {
        aligns: Vec<Alignment>,
        head: Vec<String>,
        cells: Vec<String>,
    },
    TableHead,
    TableRow,
    TableCell,
    Footnote(String),
    Code {
        lang: Option<String>,
        text: String,
    },
    Html(String),
    /// Constructs this converter does not render (definition lists' frames
    /// are handled as plain blocks, metadata is dropped).
    Skip,
}

struct Frame {
    kind: Kind,
    parts: Vec<String>,
    text: String,
    soft_break: bool,
}

impl Frame {
    fn new(kind: Kind) -> Frame {
        Frame {
            kind,
            parts: Vec::new(),
            text: String::new(),
            soft_break: false,
        }
    }

    fn flush(&mut self) {
        if !self.text.is_empty() {
            self.parts.push(lit(&self.text));
            self.text.clear();
        }
        self.soft_break = false;
    }

    fn push_text(&mut self, t: &str) {
        if self.soft_break {
            self.soft_break = false;
            // A line break inside a Japanese sentence is not a space.
            let glue = self.text.chars().next_back().is_some_and(is_cjk)
                && t.chars().next().is_some_and(is_cjk);
            if !glue {
                self.text.push(' ');
            }
        }
        self.text.push_str(t);
    }

    fn push_part(&mut self, p: String) {
        if self.soft_break {
            self.text.push(' ');
        }
        self.flush();
        self.parts.push(p);
    }

    fn finish(mut self) -> (Kind, Vec<String>) {
        self.flush();
        (self.kind, self.parts)
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x2E80..=0x9FFF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF | 0x20000..=0x2FFFF)
}

fn options() -> Options {
    let mut o = Options::empty();
    o.insert(Options::ENABLE_TABLES);
    o.insert(Options::ENABLE_STRIKETHROUGH);
    o.insert(Options::ENABLE_TASKLISTS);
    o.insert(Options::ENABLE_FOOTNOTES);
    o
}

/// A link target worth making clickable in a PDF.
fn absolute_url(dest: &str) -> bool {
    let lower = dest.to_ascii_lowercase();
    ["http://", "https://", "mailto:", "tel:", "ftp://"]
        .iter()
        .any(|p| lower.starts_with(p))
}

fn html_tag(html: &str) -> Option<(bool, String)> {
    let t = html.trim();
    let inner = t.strip_prefix('<')?.strip_suffix('>')?;
    let (closing, inner) = match inner.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };
    let name: String = inner
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    (!name.is_empty()).then_some((closing, name))
}

fn html_wrapper(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "u" | "ins" => ("u", "underline"),
        "sub" => ("sub", "sub"),
        "sup" => ("sup", "super"),
        "b" | "strong" => ("b", "strong"),
        "i" | "em" => ("i", "emph"),
        "s" | "del" | "strike" => ("s", "strike"),
        "mark" => ("mark", "highlight"),
        "kbd" | "code" | "tt" | "samp" => ("code", "mdxl-code"),
        _ => return None,
    })
}

/// The visible text of an HTML fragment: tags and comments removed.
fn strip_html(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        if let Some(body) = tail.strip_prefix("<!--") {
            match body.find("-->") {
                Some(end) => rest = &body[end + 3..],
                None => rest = "",
            }
            continue;
        }
        match tail.find('>') {
            Some(end) => {
                if tail[..end].to_ascii_lowercase().starts_with("<br") {
                    out.push('\n');
                }
                rest = &tail[end + 1..];
            }
            None => {
                out.push_str(tail);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&nbsp;", "\u{a0}")
}

fn placeholder(n: usize) -> String {
    format!("\u{1}FN{n}\u{1}")
}

struct Converter<'h> {
    host: &'h mut dyn MdHost,
    stack: Vec<Frame>,
    /// Footnote labels in order of first reference or definition.
    notes: Vec<String>,
    note_bodies: HashMap<String, String>,
}

impl Converter<'_> {
    fn top(&mut self) -> &mut Frame {
        if self.stack.is_empty() {
            self.stack.push(Frame::new(Kind::Root));
        }
        self.stack.last_mut().expect("the stack holds the root")
    }

    fn note_index(&mut self, label: &str) -> usize {
        match self.notes.iter().position(|l| l == label) {
            Some(i) => i,
            None => {
                self.notes.push(label.to_string());
                self.notes.len() - 1
            }
        }
    }

    fn start(&mut self, tag: Tag) {
        let kind = match tag {
            Tag::Paragraph => Kind::Paragraph,
            Tag::Heading { level, .. } => Kind::Heading(level as u8),
            Tag::BlockQuote(_) => Kind::Quote,
            Tag::CodeBlock(kind) => Kind::Code {
                lang: match kind {
                    CodeBlockKind::Fenced(info) => info
                        .split([' ', ',', '\t'])
                        .next()
                        .filter(|l| {
                            !l.is_empty()
                                && l.chars()
                                    .all(|c| c.is_ascii_alphanumeric() || "_+#-.".contains(c))
                        })
                        .map(str::to_string),
                    CodeBlockKind::Indented => None,
                },
                text: String::new(),
            },
            Tag::HtmlBlock => Kind::Html(String::new()),
            Tag::List(start) => Kind::List {
                start,
                items: Vec::new(),
            },
            Tag::Item => Kind::Item,
            Tag::FootnoteDefinition(label) => {
                self.note_index(&label);
                Kind::Footnote(label.to_string())
            }
            Tag::Table(aligns) => Kind::Table {
                aligns,
                head: Vec::new(),
                cells: Vec::new(),
            },
            Tag::TableHead => Kind::TableHead,
            Tag::TableRow => Kind::TableRow,
            Tag::TableCell => Kind::TableCell,
            Tag::Emphasis => Kind::Wrap("emph"),
            Tag::Strong => Kind::Wrap("strong"),
            Tag::Strikethrough => Kind::Wrap("strike"),
            Tag::Superscript => Kind::Wrap("super"),
            Tag::Subscript => Kind::Wrap("sub"),
            Tag::Link { dest_url, .. } => {
                Kind::Link(absolute_url(&dest_url).then(|| dest_url.to_string()))
            }
            Tag::Image { dest_url, .. } => Kind::Image {
                src: dest_url.to_string(),
                alt: String::new(),
            },
            Tag::DefinitionList | Tag::DefinitionListTitle | Tag::DefinitionListDefinition => {
                Kind::Paragraph
            }
            Tag::MetadataBlock(_) => Kind::Skip,
        };
        self.top().flush_soft();
        self.stack.push(Frame::new(kind));
    }

    fn end(&mut self) {
        // Close inline HTML wrappers the source left open inside this element.
        while matches!(self.stack.last().map(|f| &f.kind), Some(Kind::HtmlWrap(..))) {
            self.close_html_wrap();
        }
        if self.stack.len() <= 1 {
            return;
        }
        let Some(frame) = self.stack.pop() else {
            return;
        };
        let (kind, parts) = frame.finish();
        let body = seq(&parts);
        match kind {
            Kind::Root | Kind::HtmlWrap(..) => {}
            Kind::Paragraph => {
                if !parts.is_empty() {
                    self.top().push_part(format!("par({body})"));
                }
            }
            Kind::Heading(level) => self
                .top()
                .push_part(format!("heading(level: {level}, {body})")),
            Kind::Quote => self.top().push_part(format!("mdxl-quote({body})")),
            Kind::List { start, items } => {
                let items = items.join(", ");
                let call = match start {
                    Some(1) => format!("enum({items})"),
                    Some(n) => format!("enum(start: {n}, {items})"),
                    None => format!("list({items})"),
                };
                self.top().push_part(call);
            }
            Kind::Item => {
                if let Some(Frame {
                    kind: Kind::List { items, .. },
                    ..
                }) = self.stack.last_mut()
                {
                    // A trailing comma keeps a lone item an argument list.
                    items.push(body);
                }
            }
            Kind::Wrap(name) => {
                if !parts.is_empty() {
                    self.top().push_part(format!("{name}({body})"));
                }
            }
            Kind::Link(dest) => match dest {
                Some(url) if !parts.is_empty() => {
                    self.top().push_part(format!("link({}, {body})", lit(&url)));
                }
                _ => {
                    for p in parts {
                        self.top().push_part(p);
                    }
                }
            },
            Kind::Image { src, alt } => {
                let expr = self.host.image(&src, &alt).unwrap_or_else(|| {
                    if alt.is_empty() {
                        lit(&format!("[{src}]"))
                    } else {
                        lit(&format!("[{alt}]"))
                    }
                });
                self.top().push_part(expr);
            }
            Kind::Table {
                aligns,
                head,
                cells,
            } => {
                let cols = aligns.len().max(1);
                let align: Vec<&str> = aligns
                    .iter()
                    .map(|a| match a {
                        Alignment::Center => "center",
                        Alignment::Right => "right",
                        _ => "left",
                    })
                    .collect();
                let mut args = vec![
                    format!("columns: {cols}"),
                    format!("align: ({},)", align.join(", ")),
                ];
                if !head.is_empty() {
                    args.push(format!("table.header({})", head.join(", ")));
                }
                args.extend(cells);
                self.top()
                    .push_part(format!("mdxl-table({})", args.join(", ")));
            }
            Kind::TableHead | Kind::TableRow => {
                let is_head = matches!(kind, Kind::TableHead);
                if let Some(Frame {
                    kind: Kind::Table { head, cells, .. },
                    ..
                }) = self.stack.last_mut()
                {
                    if is_head {
                        head.extend(parts);
                    } else {
                        cells.extend(parts);
                    }
                }
            }
            Kind::TableCell => {
                // One argument per cell, whatever it holds.
                self.top().flush();
                self.top().parts.push(body);
            }
            Kind::Footnote(label) => {
                self.note_bodies.insert(label, body);
            }
            Kind::Code { lang, text } => {
                let text = text.strip_suffix('\n').unwrap_or(&text);
                let call = match lang {
                    Some(l) => format!("raw(block: true, lang: {}, {})", lit(&l), lit(text)),
                    None => format!("raw(block: true, {})", lit(text)),
                };
                self.top().push_part(call);
            }
            Kind::Html(html) => {
                let text = strip_html(&html);
                let text = text.trim();
                if !text.is_empty() {
                    self.top()
                        .push_part(format!("par({})", crate::header::text_expr(text)));
                }
            }
            Kind::Skip => {}
        }
    }

    fn close_html_wrap(&mut self) {
        let Some(frame) = self.stack.pop() else {
            return;
        };
        let (kind, parts) = frame.finish();
        if let Kind::HtmlWrap(_, func) = kind
            && !parts.is_empty()
        {
            let body = seq(&parts);
            self.top().push_part(format!("{func}({body})"));
        }
    }

    fn inline_html(&mut self, html: &str) {
        let Some((closing, name)) = html_tag(html) else {
            return;
        };
        if name == "br" {
            self.top().push_part("linebreak()".into());
            return;
        }
        let Some((key, func)) = html_wrapper(&name) else {
            let prefix = if closing { "</" } else { "<" };
            if html
                .strip_prefix(prefix)
                .and_then(|tail| tail.strip_suffix('>'))
                == Some(name.as_str())
                && !matches!(
                    name.as_str(),
                    "a" | "span"
                        | "div"
                        | "p"
                        | "small"
                        | "big"
                        | "font"
                        | "abbr"
                        | "cite"
                        | "time"
                        | "wbr"
                        | "hr"
                        | "img"
                        | "script"
                        | "style"
                )
            {
                self.top().push_text(html);
            }
            return;
        };
        if !closing {
            self.top().flush_soft();
            self.stack.push(Frame::new(Kind::HtmlWrap(key, func)));
        } else if matches!(self.stack.last().map(|f| &f.kind), Some(Kind::HtmlWrap(k, _)) if *k == key)
        {
            self.close_html_wrap();
        }
    }

    fn event(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(_) => self.end(),
            Event::Text(t) => match &mut self.top().kind {
                Kind::Code { text, .. } => text.push_str(&t),
                Kind::Html(html) => html.push_str(&t),
                Kind::Image { alt, .. } => alt.push_str(&t),
                Kind::Skip => {}
                _ => self.top().push_text(&t),
            },
            Event::Code(t) => match &mut self.top().kind {
                Kind::Image { alt, .. } => alt.push_str(&t),
                _ => self.top().push_part(format!("mdxl-code({})", lit(&t))),
            },
            Event::InlineMath(t) | Event::DisplayMath(t) => self.top().push_text(&t),
            Event::Html(t) => match &mut self.top().kind {
                Kind::Html(html) => html.push_str(&t),
                _ => {
                    let text = strip_html(&t);
                    if !text.trim().is_empty() {
                        self.top().push_text(text.trim());
                    }
                }
            },
            Event::InlineHtml(t) => self.inline_html(&t),
            Event::FootnoteReference(label) => {
                let n = self.note_index(&label);
                self.top().push_part(placeholder(n));
            }
            Event::SoftBreak => match &mut self.top().kind {
                Kind::Image { alt, .. } => alt.push(' '),
                _ => self.top().soft_break = true,
            },
            Event::HardBreak => self.top().push_part("linebreak()".into()),
            Event::Rule => self.top().push_part("mdxl-rule()".into()),
            Event::TaskListMarker(done) => self.top().push_part(format!("mdxl-check({done})")),
        }
    }

    fn finish(mut self) -> Vec<String> {
        while self.stack.len() > 1 {
            self.end();
            // `end` leaves unmatched HTML wrappers to their parent; make sure
            // the loop always shrinks the stack.
            if matches!(self.stack.last().map(|f| &f.kind), Some(Kind::HtmlWrap(..))) {
                self.close_html_wrap();
            }
        }
        let parts = match self.stack.pop() {
            Some(root) => root.finish().1,
            None => Vec::new(),
        };
        let notes = self.notes;
        let bodies = self.note_bodies;
        parts
            .into_iter()
            .map(|mut p| {
                // A note's body may itself refer to notes; bound the passes.
                for _ in 0..4 {
                    if !p.contains('\u{1}') {
                        break;
                    }
                    for (i, label) in notes.iter().enumerate() {
                        let mark = placeholder(i);
                        if p.contains(&mark) {
                            let replacement = match bodies.get(label) {
                                Some(body) => format!("footnote({body})"),
                                None => format!("super({})", lit(&format!("[{label}]"))),
                            };
                            p = p.replace(&mark, &replacement);
                        }
                    }
                }
                p.replace('\u{1}', "")
            })
            .collect()
    }
}

impl Frame {
    /// Turns a pending soft break into a space before something that is not text.
    fn flush_soft(&mut self) {
        if self.soft_break {
            self.soft_break = false;
            self.text.push(' ');
        }
    }
}

/// Markdown to a list of Typst expressions, one per top-level block.
pub(crate) fn blocks(md: &str, host: &mut dyn MdHost) -> Vec<String> {
    let mut conv = Converter {
        host,
        stack: vec![Frame::new(Kind::Root)],
        notes: Vec::new(),
        note_bodies: HashMap::new(),
    };
    for event in Parser::new_ext(md, options()) {
        conv.event(event);
    }
    conv.finish()
}

/// Inline Markdown (a heading's text) to one Typst content expression.
pub(crate) fn inline(md: &str, host: &mut dyn MdHost) -> String {
    let mut conv = Converter {
        host,
        stack: vec![Frame::new(Kind::Root)],
        notes: Vec::new(),
        note_bodies: HashMap::new(),
    };
    // Keep the text from being read as a block construct (`1. x`, `# x`).
    let escaped = escape_block_start(md);
    for event in Parser::new_ext(&escaped, options()) {
        match event {
            Event::Start(Tag::Paragraph) | Event::End(TagEnd::Paragraph) => {}
            other => conv.event(other),
        }
    }
    seq(&conv.finish())
}

fn escape_block_start(md: &str) -> String {
    let line = md.replace('\n', " ");
    let t = line.trim();
    let mut chars = t.chars();
    let (first, second) = (chars.next(), chars.next());
    let digits = t.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && matches!(t[digits..].chars().next(), Some('.' | ')')) {
        // `1. x` would be a list item; a backslash only escapes punctuation.
        return format!("{}\\{}", &t[..digits], &t[digits..]);
    }
    let marker = matches!(first, Some('>' | '-' | '+' | '*')) && matches!(second, None | Some(' '))
        || first == Some('#')
        || t.starts_with("```")
        || t.starts_with("~~~")
        || !t.is_empty() && t.chars().all(|c| matches!(c, '-' | '*' | '_' | ' '));
    if marker {
        format!("\\{t}")
    } else {
        t.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conv(md: &str) -> Vec<String> {
        blocks(md, &mut NoImages)
    }

    #[test]
    fn paragraphs_and_inline_styles() {
        assert_eq!(
            conv("plain **bold** *it* ~~gone~~ `code`"),
            vec![
                "par({\"plain \";strong(\"bold\");\" \";emph(\"it\");\" \";strike(\"gone\");\" \";mdxl-code(\"code\")})"
            ]
        );
        assert_eq!(conv("a\n\nb"), vec!["par(\"a\")", "par(\"b\")"]);
    }

    #[test]
    fn typst_syntax_in_text_stays_text() {
        let out = conv("#let x = 1 $y$ @ref <lab> \\ \"q\" [b] // c /* d */ = h");
        assert_eq!(
            out,
            vec!["par(\"#let x = 1 $y$ @ref <lab> \\\\ \\\"q\\\" [b] // c /* d */ = h\")"]
        );
        // Code spans and blocks are literals too.
        assert_eq!(
            conv("`#panic(\"x\")`"),
            vec!["par(mdxl-code(\"#panic(\\\"x\\\")\"))"]
        );
        assert_eq!(
            conv("```typ\n#let a = \"b\"\n```"),
            vec!["raw(block: true, lang: \"typ\", \"#let a = \\\"b\\\"\")"]
        );
        // A hostile language tag is not passed on.
        assert_eq!(
            conv("```\")+panic(\"\nx\n```"),
            vec!["raw(block: true, \"x\")"]
        );
    }

    #[test]
    fn soft_breaks_join_japanese_without_a_space() {
        assert_eq!(conv("日本語の\n文章"), vec!["par(\"日本語の文章\")"]);
        assert_eq!(conv("two\nwords"), vec!["par(\"two words\")"]);
        assert_eq!(conv("日本語\nand"), vec!["par(\"日本語 and\")"]);
        assert_eq!(conv("a  \nb"), vec!["par({\"a\";linebreak();\"b\"})"]);
        assert_eq!(conv("a\n**b**"), vec!["par({\"a \";strong(\"b\")})"]);
    }

    #[test]
    fn lists_nest() {
        assert_eq!(
            conv("- a\n- b\n  1. c\n  2. d\n"),
            vec!["list(\"a\", {\"b\";enum(\"c\", \"d\")})"]
        );
        assert_eq!(conv("3. x\n4. y\n"), vec!["enum(start: 3, \"x\", \"y\")"]);
        assert_eq!(
            conv("- [x] done\n- [ ] todo\n"),
            vec!["list({mdxl-check(true);\"done\"}, {mdxl-check(false);\"todo\"})"]
        );
        // Loose items hold paragraphs.
        assert_eq!(conv("- a\n\n- b\n"), vec!["list(par(\"a\"), par(\"b\"))"]);
    }

    #[test]
    fn quotes_rules_links_and_breaks() {
        assert_eq!(
            conv("> q1\n>\n> q2"),
            vec!["mdxl-quote({par(\"q1\");par(\"q2\")})"]
        );
        assert_eq!(conv("---"), vec!["mdxl-rule()"]);
        assert_eq!(
            conv("[t](https://example.com/a?b=1) [r](other.md)"),
            vec!["par({link(\"https://example.com/a?b=1\", \"t\");\" \";\"r\"})"]
        );
        assert_eq!(
            conv("x<br>y <u>u</u> H<sub>2</sub>O"),
            vec!["par({\"x\";linebreak();\"y \";underline(\"u\");\" H\";sub(\"2\");\"O\"})"]
        );
    }

    #[test]
    fn images_use_the_host_or_fall_back_to_the_alt_text() {
        struct Host;
        impl MdHost for Host {
            fn image(&mut self, src: &str, _: &str) -> Option<String> {
                (src == "image/a.png").then(|| "box(image(\"/a.png\"))".to_string())
            }
        }
        assert_eq!(
            blocks(
                "see ![logo](image/a.png) and ![missing one](image/b.png)",
                &mut Host
            ),
            vec!["par({\"see \";box(image(\"/a.png\"));\" and \";\"[missing one]\"})"]
        );
    }

    #[test]
    fn footnotes_are_placed_at_their_reference() {
        assert_eq!(
            conv("text[^1] more\n\n[^1]: the note"),
            vec!["par({\"text\";footnote(par(\"the note\"));\" more\"})"]
        );
        assert_eq!(
            conv("text[^x]"),
            vec!["par(\"text[^x]\")"],
            "an undefined reference is plain text to the parser"
        );
    }

    #[test]
    fn nested_tables_and_html_blocks() {
        assert_eq!(
            conv("> | a | b |\n> |:--|--:|\n> | 1 | 2 |\n"),
            vec![
                "mdxl-quote(mdxl-table(columns: 2, align: (left, right,), table.header(\"a\", \"b\"), \"1\", \"2\"))"
            ]
        );
        assert_eq!(conv("<!-- a comment -->"), Vec::<String>::new());
        assert_eq!(
            conv("<div class=\"x\">shown &amp; kept</div>"),
            vec!["par(\"shown & kept\")"]
        );
    }

    #[test]
    fn headings_inside_prose_and_inline_text() {
        assert_eq!(conv("Title\n====="), vec!["heading(level: 1, \"Title\")"]);
        assert_eq!(
            inline("売上 **2024**", &mut NoImages),
            "{\"売上 \";strong(\"2024\")}"
        );
        assert_eq!(inline("1. 概要", &mut NoImages), "\"1. 概要\"");
        assert_eq!(
            inline("# not a heading", &mut NoImages),
            "\"# not a heading\""
        );
        assert_eq!(inline("", &mut NoImages), "[]");
    }

    #[test]
    fn unbalanced_input_does_not_panic() {
        for md in [
            "<u>open",
            "</u>close",
            "**a <u>b** c</u>",
            "- a\n  - b\n    - c\n      > q\n      > ```\n      > code",
            "[^1]: only a definition",
            "| a |\n|---|\n",
            "![alt *with* `code`](x.png)",
        ] {
            let _ = conv(md);
            let _ = inline(md, &mut NoImages);
        }
    }
}
