//! Worksheet annotations, list validation, differential styles and rich strings.
use crate::color::{self, Theme};
use crate::notes::{Dropped, Notes};
use crate::xml::{self, Node};
use mdxl_core::features::{Condition, Features, ListSource, Note, Pattern, Rich, Ruby, Run};
use mdxl_core::refs::{parse_cell, parse_range};
use mdxl_core::{Book, Decl, Rect};
use rust_xlsxwriter::{
    Color, ConditionalFormatCell, ConditionalFormatCellRule as Cmp, DataValidation, Format,
    FormatPattern, Formula, Worksheet,
};

pub fn pattern(node: Node, theme: &Theme) -> Option<Pattern> {
    let p = xml::child(node, "patternFill")?;
    let kind = p.attribute("patternType")?;
    if matches!(kind, "none" | "solid") {
        return None;
    }
    let col = |tag, default: &str| {
        xml::child(p, tag)
            .and_then(|n| theme.sheet_color(n))
            .map(color::to_hex)
            .unwrap_or_else(|| default.to_owned())
    };
    Some(Pattern {
        kind: kind.to_owned(),
        fg: col("fgColor", "#000000"),
        bg: col("bgColor", "#FFFFFF"),
    })
}
pub fn differential(node: Node, theme: &Theme) -> Vec<Decl> {
    let mut d = vec![];
    if let Some(font) = xml::child(node, "font") {
        if let Some(b) = xml::child(font, "b") {
            d.push(Decl::Bold(xml::attr_bool(b, "val").unwrap_or(true)));
        }
        if let Some(c) = xml::child(font, "color").and_then(|c| theme.sheet_color(c)) {
            d.push(Decl::Color(Some(color::to_hex(c))));
        }
        if xml::flag(font, "i") {
            d.push(Decl::Italic(true));
        }
    }
    if let Some(p) = xml::path(node, &["fill", "patternFill"])
        && let Some(c) = xml::child(p, "fgColor")
            .or_else(|| xml::child(p, "bgColor"))
            .and_then(|c| theme.sheet_color(c))
    {
        d.push(Decl::Fill(Some(color::to_hex(c))));
    }
    d
}

pub fn rich(node: Node, theme: &Theme) -> Rich {
    let runs = xml::children(node, "r")
        .map(|r| {
            let p = xml::child(r, "rPr");
            Run {
                text: xml::child(r, "t")
                    .map(xml::text)
                    .map(|s| xml::unescape_ooxml(&s).replace('\r', ""))
                    .unwrap_or_default(),
                bold: p.is_some_and(|p| xml::flag(p, "b")),
                color: p
                    .and_then(|p| xml::child(p, "color"))
                    .and_then(|c| theme.sheet_color(c))
                    .map(color::to_hex),
                script: p
                    .and_then(|p| xml::child(p, "vertAlign"))
                    .and_then(|a| a.attribute("val"))
                    .map(str::to_owned),
            }
        })
        .collect();
    let ruby = xml::children(node, "rPh")
        .filter_map(|r| {
            Some(Ruby {
                start: r.attribute("sb")?.parse().ok()?,
                end: r.attribute("eb")?.parse().ok()?,
                text: xml::text(xml::child(r, "t")?),
            })
        })
        .collect();
    Rich {
        runs,
        ruby,
        hide_ruby: false,
    }
}
pub fn import_rules(
    root: Node,
    dxf: &[Vec<Decl>],
    features: &mut Features,
    name: &str,
    notes: &mut Notes,
) {
    if let Some(list) = xml::child(root, "dataValidations") {
        for v in xml::children(list, "dataValidation") {
            let source = xml::child(v, "formula1").map(xml::text).unwrap_or_default();
            if v.attribute("type") != Some("list") || source.is_empty() {
                notes.count(Dropped::DataValidation, name, 1);
                continue;
            }
            let src = if let Some(text) = source.strip_prefix('"').and_then(|s| s.strip_suffix('"'))
            {
                ListSource::Values(text.split(',').map(|x| x.replace("\"\"", "\"")).collect())
            } else {
                ListSource::Reference(source)
            };
            for rect in v
                .attribute("sqref")
                .unwrap_or("")
                .split_whitespace()
                .filter_map(parse_range)
            {
                features.lists.push((rect, src.clone()));
            }
        }
    }
    let mut rules = Vec::new();
    for block in xml::children(root, "conditionalFormatting") {
        for rule in xml::children(block, "cfRule") {
            let op = match rule.attribute("operator") {
                Some("lessThan") => "<",
                Some("greaterThan") => ">",
                Some("lessThanOrEqual") => "<=",
                Some("greaterThanOrEqual") => ">=",
                Some("equal") => "=",
                Some("notEqual") => "<>",
                _ => "",
            };
            let threshold = xml::child(rule, "formula")
                .and_then(|s| xml::text(s).parse::<f64>().ok())
                .filter(|v| v.is_finite());
            let style = rule
                .attribute("dxfId")
                .and_then(|v| v.parse::<usize>().ok())
                .and_then(|i| dxf.get(i));
            if let (Some("cellIs"), Some(value), Some(style)) =
                (rule.attribute("type"), threshold, style)
                && !op.is_empty()
                && !style.is_empty()
            {
                let priority = xml::attr_i64(rule, "priority").unwrap_or(i64::MAX);
                for rect in block
                    .attribute("sqref")
                    .unwrap_or("")
                    .split_whitespace()
                    .filter_map(parse_range)
                {
                    rules.push((
                        priority,
                        Condition {
                            range: rect,
                            op: op.into(),
                            value,
                            style: style.clone(),
                        },
                    ));
                }
            } else {
                notes.count(Dropped::ConditionalFormatting, name, 1);
            }
        }
    }
    rules.sort_by_key(|(p, _)| *p);
    features
        .conditions
        .extend(rules.into_iter().map(|(_, c)| c));
}
pub fn comments(text: &str, features: &mut Features) -> Result<(), String> {
    let doc = xml::parse(text)?;
    let root = doc.root_element();
    let authors: Vec<_> = root
        .descendants()
        .filter(|n| n.has_tag_name("author"))
        .map(xml::text)
        .collect();
    for c in root
        .descendants()
        .filter(|n| n.is_element() && matches!(n.tag_name().name(), "comment" | "threadedComment"))
    {
        let Some(at) = c.attribute("ref").and_then(parse_cell) else {
            continue;
        };
        let author = c
            .attribute("authorId")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|i| authors.get(i))
            .cloned()
            .unwrap_or_default();
        let Some(body) = xml::child(c, "text") else {
            continue;
        };
        let mut s = if c.tag_name().name() == "threadedComment" {
            xml::text(body)
        } else {
            body.descendants()
                .filter(|t| t.has_tag_name("t"))
                .map(xml::text)
                .collect()
        };
        if !author.is_empty()
            && let Some(rest) = s.strip_prefix(&format!("{author}:\n"))
        {
            s = rest.into();
        }
        features
            .notes
            .entry(at)
            .and_modify(|n| {
                n.text.push('\n');
                n.text.push_str(&s)
            })
            .or_insert(Note { author, text: s });
    }
    Ok(())
}

fn rgb(s: &str) -> Color {
    Color::RGB(u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0))
}
pub fn pattern_format(p: &Pattern, f: Format) -> Format {
    use FormatPattern::*;
    let pattern = match p.kind.as_str() {
        "mediumGray" => MediumGray,
        "darkGray" => DarkGray,
        "lightGray" => LightGray,
        "darkHorizontal" => DarkHorizontal,
        "darkVertical" => DarkVertical,
        "darkDown" => DarkDown,
        "darkUp" => DarkUp,
        "darkGrid" => DarkGrid,
        "darkTrellis" => DarkTrellis,
        "lightHorizontal" => LightHorizontal,
        "lightVertical" => LightVertical,
        "lightDown" => LightDown,
        "lightUp" => LightUp,
        "lightGrid" => LightGrid,
        "lightTrellis" => LightTrellis,
        "gray125" => Gray125,
        "gray0625" => Gray0625,
        _ => return f,
    };
    f.set_pattern(pattern)
        .set_background_color(rgb(&p.bg))
        .set_foreground_color(rgb(&p.fg))
}

pub fn export(ws: &mut Worksheet, f: &Features) -> Result<(), rust_xlsxwriter::XlsxError> {
    for (&(r, c), n) in &f.notes {
        let mut note = rust_xlsxwriter::Note::new(&n.text).add_author_prefix(false);
        if !n.author.is_empty() {
            note = note.set_author(&n.author);
        }
        ws.insert_note((r - 1) as u32, (c - 1) as u16, &note)?;
    }
    for (r, src) in &f.lists {
        let dv = DataValidation::new();
        let dv = match src {
            ListSource::Values(v) => dv.allow_list_strings(v)?,
            ListSource::Reference(s) => dv.allow_list_formula(Formula::new(s.as_str())),
        };
        ws.add_data_validation(
            (r.r1 - 1) as u32,
            (r.c1 - 1) as u16,
            (r.r2 - 1) as u32,
            (r.c2 - 1) as u16,
            &dv,
        )?;
    }
    for rule in &f.conditions {
        let v = rule.value;
        let op = match rule.op.as_str() {
            ">" => Cmp::GreaterThan(v),
            "<" => Cmp::LessThan(v),
            ">=" => Cmp::GreaterThanOrEqualTo(v),
            "<=" => Cmp::LessThanOrEqualTo(v),
            "=" => Cmp::EqualTo(v),
            _ => Cmp::NotEqualTo(v),
        };
        let mut fmt = Format::new();
        for d in &rule.style {
            fmt = match d {
                Decl::Fill(Some(c)) => fmt.set_background_color(rgb(c)),
                Decl::Color(Some(c)) => fmt.set_font_color(rgb(c)),
                Decl::Bold(true) => fmt.set_bold(),
                Decl::Italic(true) => fmt.set_italic(),
                _ => fmt,
            };
        }
        let Rect { r1, c1, r2, c2 } = rule.range;
        ws.add_conditional_format(
            (r1 - 1) as u32,
            (c1 - 1) as u16,
            (r2 - 1) as u32,
            (c2 - 1) as u16,
            &ConditionalFormatCell::new().set_rule(op).set_format(fmt),
        )?;
    }
    Ok(())
}

// The writer doesn't expose phonetic runs. Put rich cells into native OOXML
// inline strings so independent Excel readers also see the formatting and ruby.
pub fn rich_workbook(bytes: Vec<u8>, book: &Book) -> Result<Vec<u8>, String> {
    use std::io::{Cursor, Read, Write};
    if (0..book.sheet_count()).all(|i| book.meta(i).is_none_or(|m| m.features.rich.is_empty())) {
        return Ok(bytes);
    }
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..zip.len() {
        let mut file = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = file.name().map_err(|e| e.to_string())?.into_owned();
        let si = name
            .strip_prefix("xl/worksheets/sheet")
            .and_then(|s| s.strip_suffix(".xml"))
            .and_then(|s| s.parse::<u32>().ok())
            .and_then(|s| s.checked_sub(1));
        let Some((si, meta)) = si
            .and_then(|s| book.meta(s).map(|m| (s, m)))
            .filter(|(_, m)| !m.features.rich.is_empty())
        else {
            output.raw_copy_file(file).map_err(|e| e.to_string())?;
            continue;
        };
        let mut xml_text = String::new();
        file.read_to_string(&mut xml_text)
            .map_err(|e| e.to_string())?;
        let doc = xml::parse(&xml_text)?;
        let mut replacements = Vec::new();
        for cell in doc.descendants().filter(|n| n.has_tag_name("c")) {
            let Some(at) = cell.attribute("r").and_then(parse_cell) else {
                continue;
            };
            let Some(rich) = meta.features.rich.get(&at) else {
                continue;
            };
            let mdxl_core::Input::Text(plain) = book.input(si, at.0, at.1) else {
                continue;
            };
            let esc = mdxl_core::html::escape;
            let style = cell
                .attribute("s")
                .map(|s| format!(" s=\"{}\"", esc(s)))
                .unwrap_or_default();
            let ph = if !rich.hide_ruby && !rich.ruby.is_empty() {
                " ph=\"1\""
            } else {
                ""
            };
            let mut text = format!(
                "<c r=\"{}\"{style}{ph} t=\"inlineStr\"><is>",
                mdxl_core::refs::cell_name(at.0, at.1)
            );
            if rich
                .runs
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>()
                == plain
                && !rich.runs.is_empty()
            {
                for r in &rich.runs {
                    text.push_str("<r><rPr>");
                    if r.bold {
                        text.push_str("<b/>");
                    }
                    if let Some(c) = r
                        .color
                        .as_deref()
                        .and_then(mdxl_core::style::normalize_color)
                    {
                        text.push_str(&format!("<color rgb=\"FF{}\"/>", &c[1..]));
                    }
                    if let Some(s @ ("superscript" | "subscript")) = r.script.as_deref() {
                        text.push_str(&format!("<vertAlign val=\"{s}\"/>"));
                    }
                    text.push_str(&format!(
                        "</rPr><t xml:space=\"preserve\">{}</t></r>",
                        esc(&r.text)
                    ));
                }
            } else {
                text.push_str(&format!("<t xml:space=\"preserve\">{}</t>", esc(&plain)));
            }
            for r in &rich.ruby {
                if r.start < r.end && r.end <= plain.encode_utf16().count() {
                    text.push_str(&format!(
                        "<rPh sb=\"{}\" eb=\"{}\"><t>{}</t></rPh>",
                        r.start,
                        r.end,
                        esc(&r.text)
                    ));
                }
            }
            text.push_str("</is></c>");
            replacements.push((cell.range(), text));
        }
        let options =
            zip::write::SimpleFileOptions::default().compression_method(file.compression());
        for (range, s) in replacements.into_iter().rev() {
            xml_text.replace_range(range, &s);
        }
        output
            .start_file(name, options)
            .map_err(|e| e.to_string())?;
        output
            .write_all(xml_text.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    Ok(output.finish().map_err(|e| e.to_string())?.into_inner())
}
