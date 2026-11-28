//! Splits a Markdown file into the blocks mdxl cares about.
//!
//! This is deliberately not a full Markdown parser: prose is kept verbatim so
//! that whatever a user writes survives a round trip. Only the constructs that
//! carry spreadsheet meaning are recognised: tables, `mermaid` fences, lone
//! images, headings, page breaks and `<!-- mdxl ... -->` directives.

#[derive(Clone, Debug, PartialEq)]
pub enum Raw {
    FrontMatter(String),
    Heading {
        level: u8,
        text: String,
    },
    Table {
        lines: Vec<String>,
    },
    Directive(String),
    PageBreak,
    Mermaid {
        code: String,
    },
    Image {
        alt: String,
        src: String,
        title: Option<String>,
    },
    Tblfm(String),
    Text(String),
}

fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ').count()
}

/// `(fence char, length, info string)` when the line opens a code fence.
fn fence_open(line: &str) -> Option<(char, usize, String)> {
    if indent_of(line) > 3 {
        return None;
    }
    let t = line.trim_start();
    let ch = t.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let len = t.chars().take_while(|c| *c == ch).count();
    if len < 3 {
        return None;
    }
    let info = t[len..].trim().to_string();
    if ch == '`' && info.contains('`') {
        return None;
    }
    Some((ch, len, info))
}

fn fence_close(line: &str, ch: char, len: usize) -> bool {
    if indent_of(line) > 3 {
        return false;
    }
    let t = line.trim();
    t.chars().all(|c| c == ch) && t.chars().count() >= len
}

fn heading(line: &str) -> Option<(u8, String)> {
    if indent_of(line) > 3 {
        return None;
    }
    let t = line.trim_start();
    let level = t.chars().take_while(|c| *c == '#').count();
    if !(1..=6).contains(&level) {
        return None;
    }
    let rest = &t[level..];
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    let mut text = rest.trim().to_string();
    // Optional closing sequence: `## Title ##`.
    let trimmed = text.trim_end_matches('#');
    if trimmed.len() != text.len() && (trimmed.is_empty() || trimmed.ends_with(' ')) {
        text = trimmed.trim().to_string();
    }
    Some((level as u8, text))
}

/// True for a GFM delimiter row such as `|:--|--:|`.
pub fn is_delimiter_row(line: &str) -> bool {
    let t = line.trim();
    if !t.contains('-') {
        return false;
    }
    let inner = t.strip_prefix('|').unwrap_or(t);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    if inner.is_empty() {
        return false;
    }
    inner.split(['|', '+']).all(|cell| {
        let c = cell.trim();
        let c = c.strip_prefix(':').unwrap_or(c);
        let c = c.strip_suffix(':').unwrap_or(c);
        !c.is_empty() && c.chars().all(|ch| ch == '-')
    })
}

fn is_page_break(line: &str) -> bool {
    let t = line.trim();
    if t == "+++"
        || t == "+++++"
        || t == "\\newpage"
        || t == "\\pagebreak"
        || t == "{{< pagebreak >}}"
    {
        return true;
    }
    let l = t.to_ascii_lowercase();
    if l.starts_with("<div") && l.ends_with("</div>") {
        let compact: String = l.chars().filter(|c| !c.is_whitespace()).collect();
        return compact.contains("page-break-after:always")
            || compact.contains("break-after:page")
            || compact.contains("page-break-before:always")
            || compact.contains("class=\"page-break\"")
            || compact.contains("class=\"pagebreak\"");
    }
    false
}

/// A paragraph that is exactly one image: `![alt](src "title")`.
fn lone_image(line: &str) -> Option<(String, String, Option<String>)> {
    let t = line.trim();
    let rest = t.strip_prefix("![")?;
    let close = rest.find("](")?;
    let alt = &rest[..close];
    if alt.contains('[') || alt.contains(']') {
        return None;
    }
    let inner = rest[close + 2..].strip_suffix(')')?;
    if inner.contains(')') && !inner.contains('"') {
        return None;
    }
    let inner = inner.trim();
    let (src, title) = match inner.find(" \"") {
        Some(i) if inner.ends_with('"') => (
            inner[..i].trim(),
            Some(inner[i + 2..inner.len() - 1].to_string()),
        ),
        _ => (inner, None),
    };
    let src = src
        .strip_prefix('<')
        .and_then(|s| s.strip_suffix('>'))
        .unwrap_or(src);
    if src.is_empty() || (src.contains(' ') && !inner.starts_with('<')) {
        return None;
    }
    Some((alt.to_string(), src.to_string(), title))
}

fn starts_block(line: &str) -> bool {
    fence_open(line).is_some()
        || heading(line).is_some()
        || line.trim_start().starts_with("<!--")
        || line
            .trim_start()
            .to_ascii_uppercase()
            .starts_with("#+TBLFM:")
        || is_page_break(line)
}

/// Scans one file into blocks.
pub fn scan(source: &str) -> Vec<Raw> {
    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    let normalized = normalized.strip_prefix('\u{feff}').unwrap_or(&normalized);
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut out: Vec<Raw> = Vec::new();
    let mut text: Vec<&str> = Vec::new();
    let mut i = 0;

    fn flush(text: &mut Vec<&str>, out: &mut Vec<Raw>) {
        while text.first().is_some_and(|l| l.trim().is_empty()) {
            text.remove(0);
        }
        while text.last().is_some_and(|l| l.trim().is_empty()) {
            text.pop();
        }
        if !text.is_empty() {
            out.push(Raw::Text(text.join("\n")));
        }
        text.clear();
    }

    // YAML front matter must be the very first thing in the file.
    if lines.first().map(|l| l.trim_end()) == Some("---")
        && let Some(end) = lines
            .iter()
            .skip(1)
            .position(|l| matches!(l.trim_end(), "---" | "..."))
    {
        out.push(Raw::FrontMatter(lines[1..=end].join("\n")));
        i = end + 2;
    }

    while i < lines.len() {
        let line = lines[i];

        if let Some((ch, len, info)) = fence_open(line) {
            let mut j = i + 1;
            while j < lines.len() && !fence_close(lines[j], ch, len) {
                j += 1;
            }
            let lang = info
                .split_whitespace()
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if lang == "mermaid" {
                flush(&mut text, &mut out);
                out.push(Raw::Mermaid {
                    code: lines[i + 1..j.min(lines.len())].join("\n"),
                });
            } else {
                text.extend_from_slice(&lines[i..=j.min(lines.len() - 1)]);
            }
            i = j + 1;
            continue;
        }

        if indent_of(line) <= 3 && line.trim_start().starts_with("<!--") {
            let mut j = i;
            let mut body = String::new();
            let mut closed = false;
            while j < lines.len() {
                body.push_str(lines[j]);
                if lines[j].contains("-->") {
                    closed = true;
                    break;
                }
                body.push('\n');
                j += 1;
            }
            let trimmed = body.trim();
            let trailing = trimmed.split("-->").nth(1).map(str::trim).unwrap_or("");
            if closed && trailing.is_empty() {
                let inner = trimmed
                    .trim_start_matches("<!--")
                    .trim_end_matches("-->")
                    .trim();
                let lower = inner.to_ascii_lowercase();
                if lower.starts_with("tblfm:") {
                    flush(&mut text, &mut out);
                    out.push(Raw::Tblfm(inner[6..].trim().to_string()));
                    i = j + 1;
                    continue;
                }
                if lower == "pagebreak" || lower == "page-break" || lower == "newpage" {
                    flush(&mut text, &mut out);
                    out.push(Raw::PageBreak);
                    i = j + 1;
                    continue;
                }
                if let Some(rest) = inner.strip_prefix("mdxl")
                    && (rest.is_empty() || rest.starts_with(char::is_whitespace))
                {
                    flush(&mut text, &mut out);
                    out.push(Raw::Directive(rest.trim().to_string()));
                    i = j + 1;
                    continue;
                }
            }
            let end = j.min(lines.len() - 1);
            text.extend_from_slice(&lines[i..=end]);
            i = end + 1;
            continue;
        }

        if let Some((label, formula)) = line.trim().split_once(':')
            && label.eq_ignore_ascii_case("#+TBLFM")
        {
            flush(&mut text, &mut out);
            out.push(Raw::Tblfm(formula.trim().to_string()));
            i += 1;
            continue;
        }

        if is_page_break(line) {
            flush(&mut text, &mut out);
            out.push(Raw::PageBreak);
            i += 1;
            continue;
        }

        if let Some((level, title)) = heading(line) {
            flush(&mut text, &mut out);
            out.push(Raw::Heading { level, text: title });
            i += 1;
            continue;
        }

        // A table: a row with a pipe followed by a delimiter row.
        if indent_of(line) <= 3
            && line.contains('|')
            && i + 1 < lines.len()
            && is_delimiter_row(lines[i + 1])
            && text.last().is_none_or(|l| l.trim().is_empty())
        {
            let mut j = i + 2;
            while j < lines.len() && !lines[j].trim().is_empty() && !starts_block(lines[j]) {
                j += 1;
            }
            flush(&mut text, &mut out);
            out.push(Raw::Table {
                lines: lines[i..j].iter().map(|l| l.to_string()).collect(),
            });
            i = j;
            continue;
        }

        if let Some((alt, src, title)) = lone_image(line)
            && text.last().is_none_or(|l| l.trim().is_empty())
            && lines
                .get(i + 1)
                .is_none_or(|l| l.trim().is_empty() || l.trim_start().starts_with("<!--"))
        {
            flush(&mut text, &mut out);
            out.push(Raw::Image { alt, src, title });
            i += 1;
            continue;
        }

        text.push(line);
        i += 1;
    }
    flush(&mut text, &mut out);
    out
}

/// Strips inline Markdown from heading text to get a plain name.
pub fn plain_text(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            }
            '*' | '`' | '~' => {}
            '_' => {
                let boundary = out.is_empty()
                    || out.ends_with(' ')
                    || chars.peek().is_none_or(|n| *n == ' ' || *n == '_');
                if !boundary {
                    out.push('_');
                }
            }
            _ => out.push(c),
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_blocks() {
        let src = "---\ntitle: T\n---\n\n# 売上\n\nintro text\nsecond line\n\n| a | b |\n|---|--:|\n| 1 | `=A2*2` |\n\n<!-- mdxl\ncols: A=100\n-->\n\n+++\n\n```mermaid\nflowchart LR\n  A --> B\n```\n<!-- mdxl at: C1 -->\n\n![logo](image/logo.png \"Logo\")\n";
        let blocks = scan(src);
        assert_eq!(
            blocks,
            vec![
                Raw::FrontMatter("title: T".into()),
                Raw::Heading {
                    level: 1,
                    text: "売上".into()
                },
                Raw::Text("intro text\nsecond line".into()),
                Raw::Table {
                    lines: vec![
                        "| a | b |".into(),
                        "|---|--:|".into(),
                        "| 1 | `=A2*2` |".into()
                    ]
                },
                Raw::Directive("cols: A=100".into()),
                Raw::PageBreak,
                Raw::Mermaid {
                    code: "flowchart LR\n  A --> B".into()
                },
                Raw::Directive("at: C1".into()),
                Raw::Image {
                    alt: "logo".into(),
                    src: "image/logo.png".into(),
                    title: Some("Logo".into())
                },
            ]
        );
    }

    #[test]
    fn code_fences_hide_tables() {
        let src = "```\n| a | b |\n|---|---|\n# not heading\n```\n\n~~~mermaid\npie\n~~~";
        let blocks = scan(src);
        assert_eq!(blocks.len(), 2);
        assert!(matches!(&blocks[0], Raw::Text(t) if t.contains("| a | b |")));
        assert!(matches!(&blocks[1], Raw::Mermaid { code } if code == "pie"));
    }

    #[test]
    fn page_break_aliases() {
        for s in [
            "+++",
            "\\newpage",
            "<!-- pagebreak -->",
            "<div style=\"page-break-after: always\"></div>",
        ] {
            assert_eq!(scan(s), vec![Raw::PageBreak], "{s}");
        }
        assert!(matches!(&scan("<!-- a note -->")[0], Raw::Text(_)));
    }

    #[test]
    fn delimiter_rows() {
        assert!(is_delimiter_row("|---|:-:|--:|"));
        assert!(is_delimiter_row("--- | ---"));
        assert!(is_delimiter_row("|-|"));
        assert!(!is_delimiter_row("| a | b |"));
        assert!(!is_delimiter_row("---x"));
    }

    #[test]
    fn images_and_inline_images() {
        assert!(
            matches!(&scan("![a](image/x.png)")[0], Raw::Image { src, .. } if src == "image/x.png")
        );
        assert!(matches!(&scan("text ![a](x.png) more")[0], Raw::Text(_)));
        assert!(matches!(&scan("line\n![a](x.png)")[0], Raw::Text(_)));
    }

    #[test]
    fn headings() {
        assert_eq!(heading("## Title ##"), Some((2, "Title".into())));
        assert_eq!(heading("#NoSpace"), None);
        assert_eq!(heading("#"), Some((1, String::new())));
        assert_eq!(plain_text("**Sales** `2024` a_b"), "Sales 2024 a_b");
    }

    #[test]
    fn table_needs_blank_line_before() {
        let blocks = scan("para\n| a |\n|---|\n| 1 |");
        assert_eq!(blocks.len(), 1);
        assert!(matches!(&blocks[0], Raw::Text(_)));
    }
}
