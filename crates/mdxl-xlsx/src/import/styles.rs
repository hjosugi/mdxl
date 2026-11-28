//! `xl/styles.xml` -> one complete [`CellStyle`] per cell format (`cellXfs`).

use std::collections::HashMap;

use mdxl_core::style::{CellStyle, Edge, HAlign, Line, VAlign};

use crate::color::{self, Rgb, Theme};
use crate::numfmt;
use crate::units;
use crate::xml::{self, Node};

/// More formats than this are not kept; Excel itself stops at 65,490.
const MAX_XFS: usize = 70_000;

#[derive(Clone, Debug)]
pub struct Xf {
    pub style: CellStyle,
    pub pattern: Option<mdxl_core::features::Pattern>,
    /// The fill was a pattern or gradient and has been flattened to one colour.
    pub approximated_fill: bool,
}

#[derive(Clone, Debug)]
pub struct StyleSheet {
    pub xfs: Vec<Xf>,
    pub differential: Vec<Vec<mdxl_core::Decl>>,
    /// Font of the Normal style: the unit of column widths.
    pub font: String,
    pub font_size: f64,
}

impl Default for StyleSheet {
    fn default() -> Self {
        StyleSheet {
            xfs: Vec::new(),
            differential: Vec::new(),
            // What Excel assumes for a workbook without styles.
            font: "Calibri".to_string(),
            font_size: 11.0,
        }
    }
}

impl StyleSheet {
    pub fn base(&self) -> CellStyle {
        CellStyle {
            font: self.font.clone(),
            size: self.font_size,
            ..CellStyle::default()
        }
    }

    /// The style for a cell's `s` attribute; unknown indices get the default.
    pub fn style(&self, xf: u32) -> CellStyle {
        self.xfs
            .get(xf as usize)
            .map(|x| x.style.clone())
            .unwrap_or_else(|| self.base())
    }
}

#[derive(Clone, Debug)]
struct Font {
    name: String,
    size: f64,
    bold: bool,
    italic: bool,
    underline: u8,
    strike: bool,
    color: Option<String>,
}

#[derive(Clone, Debug, Default)]
struct Border {
    top: Option<Edge>,
    right: Option<Edge>,
    bottom: Option<Edge>,
    left: Option<Edge>,
    diag_up: Option<Edge>,
    diag_down: Option<Edge>,
}

/// Black text is the default: keeping it implicit avoids a colour rule on
/// every cell of files that spell it out.
fn text_color(c: Option<Rgb>) -> Option<String> {
    c.filter(|c| *c != (0, 0, 0)).map(color::to_hex)
}

fn parse_font(node: Node, theme: &Theme) -> Font {
    let underline = match xml::child(node, "u") {
        None => 0,
        Some(u) => match u.attribute("val").unwrap_or("single") {
            "none" => 0,
            "double" | "doubleAccounting" => 2,
            _ => 1,
        },
    };
    Font {
        name: xml::child(node, "name")
            .or_else(|| xml::child(node, "rFont"))
            .and_then(|n| n.attribute("val"))
            .filter(|n| !n.trim().is_empty())
            .unwrap_or("Calibri")
            .to_string(),
        size: xml::child(node, "sz")
            .and_then(|n| xml::attr_f64(n, "val"))
            .filter(|v| *v >= 1.0 && *v <= 409.0)
            .map_or(11.0, units::round2),
        bold: xml::flag(node, "b"),
        italic: xml::flag(node, "i"),
        underline,
        strike: xml::flag(node, "strike"),
        color: text_color(xml::child(node, "color").and_then(|c| theme.sheet_color(c))),
    }
}

/// How much of the pattern colour shows in a pattern fill.
fn pattern_density(pattern: &str) -> f64 {
    match pattern {
        "darkGray" => 0.75,
        "mediumGray" => 0.5,
        "lightGray" => 0.25,
        "gray125" => 0.125,
        "gray0625" => 0.0625,
        "darkHorizontal" | "darkVertical" | "darkDown" | "darkUp" | "darkGrid" | "darkTrellis" => {
            0.5
        }
        _ => 0.25,
    }
}

/// A fill as one colour, and whether that loses a pattern.
fn parse_fill(node: Node, theme: &Theme) -> (Option<String>, bool) {
    if let Some(g) = xml::child(node, "gradientFill") {
        let first = xml::children(g, "stop")
            .filter_map(|s| xml::child(s, "color"))
            .find_map(|c| theme.sheet_color(c));
        return (first.map(color::to_hex), true);
    }
    let Some(p) = xml::child(node, "patternFill") else {
        return (None, false);
    };
    let fg = xml::child(p, "fgColor").and_then(|c| theme.sheet_color(c));
    let bg = xml::child(p, "bgColor").and_then(|c| theme.sheet_color(c));
    match p.attribute("patternType").unwrap_or("none") {
        "none" => (None, false),
        "solid" => (fg.or(bg).map(color::to_hex), false),
        other => {
            let mixed = color::blend(
                bg.unwrap_or((255, 255, 255)),
                fg.unwrap_or((0, 0, 0)),
                pattern_density(other),
            );
            (Some(color::to_hex(mixed)), true)
        }
    }
}

fn parse_edge(node: Option<Node>, theme: &Theme) -> Option<Edge> {
    let node = node?;
    let style = node.attribute("style")?;
    if style == "none" {
        return None;
    }
    // Unknown names still mean "a line is here".
    let line = Line::ALL
        .into_iter()
        .find(|l| l.ooxml() == style)
        .unwrap_or(Line::Thin);
    let color = xml::child(node, "color")
        .and_then(|c| theme.sheet_color(c))
        .unwrap_or((0, 0, 0));
    Some(Edge {
        line,
        color: color::to_hex(color),
    })
}

fn parse_border(node: Node, theme: &Theme) -> Border {
    let side = |names: &[&str]| {
        names
            .iter()
            .find_map(|n| parse_edge(xml::child(node, n), theme))
    };
    let diagonal = side(&["diagonal"]);
    Border {
        top: side(&["top"]),
        right: side(&["right", "end"]),
        bottom: side(&["bottom"]),
        left: side(&["left", "start"]),
        diag_up: diagonal
            .clone()
            .filter(|_| xml::attr_bool(node, "diagonalUp").unwrap_or(false)),
        diag_down: diagonal.filter(|_| xml::attr_bool(node, "diagonalDown").unwrap_or(false)),
    }
}

fn apply_alignment(node: Node, s: &mut CellStyle) {
    s.halign = match node.attribute("horizontal").unwrap_or("general") {
        "left" => HAlign::Left,
        "center" => HAlign::Center,
        "right" => HAlign::Right,
        "fill" => HAlign::Fill,
        "justify" => HAlign::Justify,
        "centerContinuous" => HAlign::CenterAcross,
        "distributed" => HAlign::Distributed,
        _ => HAlign::General,
    };
    s.valign = match node.attribute("vertical").unwrap_or("bottom") {
        "top" => VAlign::Top,
        "center" => VAlign::Middle,
        "justify" => VAlign::Justify,
        "distributed" => VAlign::Distributed,
        _ => VAlign::Bottom,
    };
    s.wrap = xml::attr_bool(node, "wrapText").unwrap_or(false);
    s.shrink = xml::attr_bool(node, "shrinkToFit").unwrap_or(false);
    s.indent = xml::attr_i64(node, "indent").unwrap_or(0).clamp(0, 250) as u8;
    // 0..=90 turns the text counter-clockwise, 91..=180 clockwise by
    // (value - 90), and 255 stacks the letters top to bottom.
    match xml::attr_i64(node, "textRotation").unwrap_or(0) {
        255 => s.vertical = true,
        v @ 1..=90 => s.rotate = v as i16,
        v @ 91..=180 => s.rotate = (90 - v) as i16,
        _ => {}
    }
}

/// Parses `styles.xml`. Palette overrides found there are added to `theme`.
pub fn parse(text: &str, theme: &mut Theme) -> Result<StyleSheet, String> {
    let doc = xml::parse(text)?;
    let root = doc.root_element();

    if let Some(palette) = xml::path(root, &["colors", "indexedColors"]) {
        theme.indexed = xml::children(palette, "rgbColor")
            .map(|c| {
                c.attribute("rgb")
                    .and_then(color::parse_hex)
                    .unwrap_or((0, 0, 0))
            })
            .take(256)
            .collect();
    }
    let theme: &Theme = theme;

    let list = |parent: &str, item: &'static str| -> Vec<Node> {
        xml::child(root, parent)
            .map(|p| xml::children(p, item).take(MAX_XFS).collect())
            .unwrap_or_default()
    };

    let fonts: Vec<Font> = list("fonts", "font")
        .into_iter()
        .map(|n| parse_font(n, theme))
        .collect();
    let patterns: Vec<_> = list("fills", "fill")
        .into_iter()
        .map(|f| crate::features::pattern(f, theme))
        .collect();
    let fills: Vec<(Option<String>, bool)> = list("fills", "fill")
        .into_iter()
        .map(|n| parse_fill(n, theme))
        .collect();
    let borders: Vec<Border> = list("borders", "border")
        .into_iter()
        .map(|n| parse_border(n, theme))
        .collect();
    let custom_formats: HashMap<u32, String> = list("numFmts", "numFmt")
        .into_iter()
        .filter_map(|n| {
            Some((
                n.attribute("numFmtId")?.parse().ok()?,
                n.attribute("formatCode")?.to_string(),
            ))
        })
        .collect();

    // The Normal style's font is the workbook default.
    let style_xfs = list("cellStyleXfs", "xf");
    let normal_font = xml::child(root, "cellStyles")
        .and_then(|cs| {
            xml::children(cs, "cellStyle")
                .find(|s| s.attribute("builtinId") == Some("0"))
                .and_then(|s| xml::attr_i64(s, "xfId"))
        })
        .or(Some(0))
        .and_then(|i| style_xfs.get(i as usize))
        .and_then(|xf| xml::attr_i64(*xf, "fontId"))
        .unwrap_or(0);
    let default = fonts
        .get(normal_font as usize)
        .or_else(|| fonts.first())
        .cloned();
    let (font, font_size) = default
        .map(|f| (f.name, f.size))
        .unwrap_or_else(|| ("Calibri".to_string(), 11.0));
    let japanese = units::is_japanese_font(&font);

    let index = |xf: Node, name: &str| xml::attr_i64(xf, name).unwrap_or(0).max(0) as usize;
    let xfs = list("cellXfs", "xf")
        .into_iter()
        .map(|xf| {
            let mut s = CellStyle {
                font: font.clone(),
                size: font_size,
                ..CellStyle::default()
            };
            if let Some(f) = fonts.get(index(xf, "fontId")) {
                s.font = f.name.clone();
                s.size = f.size;
                s.bold = f.bold;
                s.italic = f.italic;
                s.underline = f.underline;
                s.strike = f.strike;
                s.color = f.color.clone();
            }
            let mut approximated_fill = false;
            if let Some((fill, approx)) = fills.get(index(xf, "fillId")) {
                s.fill = fill.clone();
                approximated_fill = *approx;
            }
            if let Some(b) = borders.get(index(xf, "borderId")) {
                s.top = b.top.clone();
                s.right = b.right.clone();
                s.bottom = b.bottom.clone();
                s.left = b.left.clone();
                s.diag_up = b.diag_up.clone();
                s.diag_down = b.diag_down.clone();
            }
            let fmt_id = index(xf, "numFmtId") as u32;
            s.format = custom_formats
                .get(&fmt_id)
                .map(|c| numfmt::normalize(c))
                .or_else(|| numfmt::builtin(fmt_id, japanese).map(str::to_string))
                .unwrap_or_else(|| "general".to_string());
            if let Some(a) = xml::child(xf, "alignment") {
                apply_alignment(a, &mut s);
            }
            s.quote_prefix = xml::attr_bool(xf, "quotePrefix").unwrap_or(false);
            Xf {
                pattern: patterns.get(index(xf, "fillId")).cloned().flatten(),
                style: s,
                approximated_fill,
            }
        })
        .collect();

    Ok(StyleSheet {
        differential: list("dxfs", "dxf")
            .into_iter()
            .map(|d| crate::features::differential(d, theme))
            .collect(),
        xfs,
        font,
        font_size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const STYLES: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
<numFmts count="1"><numFmt numFmtId="164" formatCode="#,##0&quot;円&quot;"/></numFmts>
<fonts count="3">
 <font><sz val="10.5"/><color theme="1"/><name val="ＭＳ Ｐゴシック"/><family val="3"/><charset val="128"/></font>
 <font><b/><i val="0"/><u val="double"/><strike/><sz val="14"/><color rgb="FFFF0000"/><name val="Meiryo"/></font>
 <font><u/><sz val="9"/><color theme="4" tint="-0.249977111117893"/><name val="Arial"/></font>
</fonts>
<fills count="4">
 <fill><patternFill patternType="none"/></fill>
 <fill><patternFill patternType="gray125"/></fill>
 <fill><patternFill patternType="solid"><fgColor rgb="FFD9D9D9"/><bgColor indexed="64"/></patternFill></fill>
 <fill><patternFill patternType="mediumGray"><fgColor rgb="FF000000"/><bgColor rgb="FFFFFFFF"/></patternFill></fill>
</fills>
<borders count="2">
 <border><left/><right/><top/><bottom/><diagonal/></border>
 <border diagonalUp="1"><left style="hair"><color auto="1"/></left><right style="mediumDashDotDot"><color rgb="FF0000FF"/></right><top style="double"><color indexed="10"/></top><bottom style="slantDashDot"/><diagonal style="dotted"><color theme="1"/></diagonal></border>
</borders>
<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>
<cellXfs count="4">
 <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
 <xf numFmtId="164" fontId="1" fillId="2" borderId="1" xfId="0" quotePrefix="1"><alignment horizontal="centerContinuous" vertical="center" wrapText="1" indent="2" textRotation="255" shrinkToFit="1"/></xf>
 <xf numFmtId="38" fontId="2" fillId="3" borderId="0" xfId="0"><alignment horizontal="distributed" vertical="top" textRotation="135"/></xf>
 <xf numFmtId="14" fontId="9" fillId="9" borderId="9" xfId="0"><alignment textRotation="45"/></xf>
</cellXfs>
<cellStyles count="1"><cellStyle name="標準" xfId="0" builtinId="0"/></cellStyles>
<colors><indexedColors><rgbColor rgb="00000000"/><rgbColor rgb="00FFFFFF"/><rgbColor rgb="00123456"/></indexedColors></colors>
</styleSheet>"##;

    #[test]
    fn every_style_attribute_is_read() {
        let mut theme = Theme::default();
        let sheet = parse(STYLES, &mut theme).unwrap();
        assert_eq!(sheet.font, "ＭＳ Ｐゴシック");
        assert_eq!(sheet.font_size, 10.5);
        assert_eq!(theme.indexed(2), Some((0x12, 0x34, 0x56)));

        // The default format is the base style: black theme text stays implicit.
        assert_eq!(sheet.style(0), sheet.base());
        assert_eq!(sheet.style(999), sheet.base());

        let s = sheet.style(1);
        assert!(s.bold && !s.italic && s.strike);
        assert_eq!(s.underline, 2);
        assert_eq!((s.font.as_str(), s.size), ("Meiryo", 14.0));
        assert_eq!(s.color.as_deref(), Some("#FF0000"));
        assert_eq!(s.fill.as_deref(), Some("#D9D9D9"));
        assert_eq!(s.format, "#,##0\"円\"");
        assert_eq!(s.halign, HAlign::CenterAcross);
        assert_eq!(s.valign, VAlign::Middle);
        assert!(s.wrap && s.shrink && s.vertical && s.quote_prefix);
        assert_eq!((s.indent, s.rotate), (2, 0));
        assert_eq!(s.left, Some(Edge::new(Line::Hair, "#000000")));
        assert_eq!(s.right, Some(Edge::new(Line::MediumDashDotDot, "#0000FF")));
        // Indexed 10 comes from the default palette: the override is shorter.
        assert_eq!(s.top, Some(Edge::new(Line::Double, "#FF0000")));
        assert_eq!(s.bottom, Some(Edge::new(Line::SlantDashDot, "#000000")));
        assert_eq!(s.diag_up, Some(Edge::new(Line::Dotted, "#000000")));
        assert_eq!(s.diag_down, None);
        assert!(!sheet.xfs[1].approximated_fill);

        let s = sheet.style(2);
        assert_eq!(s.underline, 1);
        assert_eq!(s.format, "#,##0_);[Red](#,##0)");
        assert_eq!((s.halign, s.valign), (HAlign::Distributed, VAlign::Top));
        assert_eq!(s.rotate, -45);
        assert_eq!(s.fill.as_deref(), Some("#808080"));
        assert!(sheet.xfs[2].approximated_fill);
        assert!(s.color.is_some());

        // Ids pointing nowhere fall back to the defaults; a Japanese default
        // font selects the Japanese built-in date format.
        let s = sheet.style(3);
        assert_eq!(s.font, "ＭＳ Ｐゴシック");
        assert_eq!(s.format, "yyyy/m/d");
        assert_eq!(s.rotate, 45);
        assert_eq!(s.fill, None);
    }

    #[test]
    fn all_thirteen_border_styles() {
        for line in Line::ALL {
            let xml = format!(
                r#"<styleSheet><borders><border/><border><top style="{}"/></border></borders><cellXfs><xf/><xf borderId="1"/></cellXfs></styleSheet>"#,
                line.ooxml()
            );
            let sheet = parse(&xml, &mut Theme::default()).unwrap();
            assert_eq!(sheet.style(1).top.unwrap().line, line);
        }
    }

    #[test]
    fn empty_or_broken_input() {
        let sheet = parse("<styleSheet/>", &mut Theme::default()).unwrap();
        assert_eq!((sheet.font.as_str(), sheet.font_size), ("Calibri", 11.0));
        assert!(sheet.xfs.is_empty());
        assert!(parse("<styleSheet>", &mut Theme::default()).is_err());
    }
}
