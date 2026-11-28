//! Cell styles.
//!
//! [`CellStyle`] is the complete, engine-independent description of how a cell
//! looks. The formula engine stores the subset it understands; everything else
//! (hair/dashed borders, fractional font sizes, vertical text, shrink-to-fit,
//! indent ...) lives in an [`Extra`] record beside it. Grid-paper style
//! workbooks depend on those details, so they are first-class here.

use ironcalc_base::types as ic;

/// Border line styles: the full set Excel offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Line {
    Hair,
    Thin,
    Dotted,
    Dashed,
    DashDot,
    DashDotDot,
    Medium,
    MediumDashed,
    MediumDashDot,
    MediumDashDotDot,
    SlantDashDot,
    Thick,
    Double,
}

impl Line {
    pub const ALL: [Line; 13] = [
        Line::Hair,
        Line::Thin,
        Line::Dotted,
        Line::Dashed,
        Line::DashDot,
        Line::DashDotDot,
        Line::Medium,
        Line::MediumDashed,
        Line::MediumDashDot,
        Line::MediumDashDotDot,
        Line::SlantDashDot,
        Line::Thick,
        Line::Double,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Line::Hair => "hair",
            Line::Thin => "thin",
            Line::Dotted => "dotted",
            Line::Dashed => "dashed",
            Line::DashDot => "dash-dot",
            Line::DashDotDot => "dash-dot-dot",
            Line::Medium => "medium",
            Line::MediumDashed => "medium-dashed",
            Line::MediumDashDot => "medium-dash-dot",
            Line::MediumDashDotDot => "medium-dash-dot-dot",
            Line::SlantDashDot => "slant-dash-dot",
            Line::Thick => "thick",
            Line::Double => "double",
        }
    }

    pub fn parse(s: &str) -> Option<Line> {
        let key: String = s
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .to_ascii_lowercase();
        Line::ALL
            .into_iter()
            .find(|l| l.name().replace('-', "") == key)
    }

    /// The name used in SpreadsheetML (`mediumDashDot`, ...).
    pub fn ooxml(self) -> &'static str {
        match self {
            Line::Hair => "hair",
            Line::Thin => "thin",
            Line::Dotted => "dotted",
            Line::Dashed => "dashed",
            Line::DashDot => "dashDot",
            Line::DashDotDot => "dashDotDot",
            Line::Medium => "medium",
            Line::MediumDashed => "mediumDashed",
            Line::MediumDashDot => "mediumDashDot",
            Line::MediumDashDotDot => "mediumDashDotDot",
            Line::SlantDashDot => "slantDashDot",
            Line::Thick => "thick",
            Line::Double => "double",
        }
    }

    /// Stroke width in CSS pixels.
    pub fn width(self) -> f64 {
        match self {
            Line::Hair => 0.5,
            Line::Thin | Line::Dotted | Line::Dashed | Line::DashDot | Line::DashDotDot => 1.0,
            Line::Medium
            | Line::MediumDashed
            | Line::MediumDashDot
            | Line::MediumDashDotDot
            | Line::SlantDashDot => 2.0,
            Line::Thick | Line::Double => 3.0,
        }
    }

    /// Dash pattern as multiples of the stroke width; empty means solid.
    pub fn dash(self) -> &'static [f64] {
        match self {
            Line::Hair => &[1.0, 1.0],
            Line::Dotted => &[2.0, 2.0],
            Line::Dashed => &[4.0, 2.0],
            Line::DashDot => &[8.0, 3.0, 3.0, 3.0],
            Line::DashDotDot => &[8.0, 3.0, 3.0, 3.0, 3.0, 3.0],
            Line::MediumDashed => &[4.0, 1.5],
            Line::MediumDashDot | Line::SlantDashDot => &[5.0, 1.5, 1.5, 1.5],
            Line::MediumDashDotDot => &[5.0, 1.5, 1.5, 1.5, 1.5, 1.5],
            _ => &[],
        }
    }

    /// Which line wins where two cells disagree about a shared edge.
    pub fn weight(self) -> u8 {
        match self {
            Line::Double => 13,
            Line::Thick => 12,
            Line::Medium => 11,
            Line::MediumDashed => 10,
            Line::MediumDashDot => 9,
            Line::SlantDashDot => 8,
            Line::MediumDashDotDot => 7,
            Line::Thin => 6,
            Line::Dashed => 5,
            Line::DashDot => 4,
            Line::DashDotDot => 3,
            Line::Dotted => 2,
            Line::Hair => 1,
        }
    }

    /// Closest CSS `border-style`.
    pub fn css(self) -> &'static str {
        match self {
            Line::Double => "double",
            Line::Hair | Line::Dotted => "dotted",
            Line::Dashed
            | Line::DashDot
            | Line::DashDotDot
            | Line::MediumDashed
            | Line::MediumDashDot
            | Line::MediumDashDotDot
            | Line::SlantDashDot => "dashed",
            _ => "solid",
        }
    }

    fn to_engine(self) -> ic::BorderStyle {
        match self {
            Line::Hair | Line::Thin => ic::BorderStyle::Thin,
            Line::Dotted | Line::Dashed | Line::DashDot | Line::DashDotDot => {
                ic::BorderStyle::Dotted
            }
            Line::Medium => ic::BorderStyle::Medium,
            Line::MediumDashed => ic::BorderStyle::MediumDashed,
            Line::MediumDashDot => ic::BorderStyle::MediumDashDot,
            Line::MediumDashDotDot => ic::BorderStyle::MediumDashDotDot,
            Line::SlantDashDot => ic::BorderStyle::SlantDashDot,
            Line::Thick => ic::BorderStyle::Thick,
            Line::Double => ic::BorderStyle::Double,
        }
    }

    fn from_engine(b: &ic::BorderStyle) -> Line {
        match b {
            ic::BorderStyle::Thin => Line::Thin,
            ic::BorderStyle::Medium => Line::Medium,
            ic::BorderStyle::Thick => Line::Thick,
            ic::BorderStyle::Double => Line::Double,
            ic::BorderStyle::Dotted => Line::Dotted,
            ic::BorderStyle::SlantDashDot => Line::SlantDashDot,
            ic::BorderStyle::MediumDashed => Line::MediumDashed,
            ic::BorderStyle::MediumDashDotDot => Line::MediumDashDotDot,
            ic::BorderStyle::MediumDashDot => Line::MediumDashDot,
        }
    }

    /// True when the engine can represent this line exactly.
    fn engine_exact(self) -> bool {
        Line::from_engine(&self.to_engine()) == self
    }
}

/// One border edge.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Edge {
    pub line: Line,
    /// `#RRGGBB`.
    pub color: String,
}

impl Edge {
    pub fn new(line: Line, color: &str) -> Edge {
        Edge {
            line,
            color: normalize_color(color).unwrap_or_else(|| "#000000".into()),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HAlign {
    #[default]
    General,
    Left,
    Center,
    Right,
    Justify,
    Fill,
    CenterAcross,
    Distributed,
}

impl HAlign {
    pub fn name(self) -> &'static str {
        match self {
            HAlign::General => "general",
            HAlign::Left => "left",
            HAlign::Center => "center",
            HAlign::Right => "right",
            HAlign::Justify => "justify",
            HAlign::Fill => "fill",
            HAlign::CenterAcross => "center-across",
            HAlign::Distributed => "distributed",
        }
    }
    pub fn parse(s: &str) -> Option<HAlign> {
        Some(match s.to_ascii_lowercase().as_str() {
            "general" | "auto" => HAlign::General,
            "left" => HAlign::Left,
            "center" | "centre" => HAlign::Center,
            "right" => HAlign::Right,
            "justify" => HAlign::Justify,
            "fill" => HAlign::Fill,
            "center-across" | "centercontinuous" | "center-continuous" => HAlign::CenterAcross,
            "distributed" => HAlign::Distributed,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VAlign {
    Top,
    Middle,
    #[default]
    Bottom,
    Justify,
    Distributed,
}

impl VAlign {
    pub fn name(self) -> &'static str {
        match self {
            VAlign::Top => "top",
            VAlign::Middle => "middle",
            VAlign::Bottom => "bottom",
            VAlign::Justify => "justify",
            VAlign::Distributed => "distributed",
        }
    }
    pub fn parse(s: &str) -> Option<VAlign> {
        Some(match s.to_ascii_lowercase().as_str() {
            "top" => VAlign::Top,
            "middle" | "center" | "centre" => VAlign::Middle,
            "bottom" => VAlign::Bottom,
            "justify" => VAlign::Justify,
            "distributed" => VAlign::Distributed,
            _ => return None,
        })
    }
}

/// Everything about how one cell is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct CellStyle {
    pub bold: bool,
    pub italic: bool,
    /// 0 none, 1 single, 2 double.
    pub underline: u8,
    pub strike: bool,
    pub font: String,
    /// Points. Fractional sizes such as 10.5 are kept.
    pub size: f64,
    pub color: Option<String>,
    pub fill: Option<String>,
    pub halign: HAlign,
    pub valign: VAlign,
    pub wrap: bool,
    pub shrink: bool,
    pub indent: u8,
    /// Degrees, -90..=90.
    pub rotate: i16,
    /// Stacked top-to-bottom text (tategaki).
    pub vertical: bool,
    /// Excel number format code; `general` when unset.
    pub format: String,
    pub top: Option<Edge>,
    pub right: Option<Edge>,
    pub bottom: Option<Edge>,
    pub left: Option<Edge>,
    pub diag_up: Option<Edge>,
    pub diag_down: Option<Edge>,
    pub quote_prefix: bool,
}

pub const DEFAULT_FONT: &str = "Yu Gothic";
pub const DEFAULT_SIZE: f64 = 11.0;

impl Default for CellStyle {
    fn default() -> Self {
        CellStyle {
            bold: false,
            italic: false,
            underline: 0,
            strike: false,
            font: DEFAULT_FONT.to_string(),
            size: DEFAULT_SIZE,
            color: None,
            fill: None,
            halign: HAlign::General,
            valign: VAlign::Bottom,
            wrap: false,
            shrink: false,
            indent: 0,
            rotate: 0,
            vertical: false,
            format: "general".to_string(),
            top: None,
            right: None,
            bottom: None,
            left: None,
            diag_up: None,
            diag_down: None,
            quote_prefix: false,
        }
    }
}

/// The part of a [`CellStyle`] the engine has no field for.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extra {
    /// Font size in hundredths of a point, when not a whole number.
    pub size: Option<u32>,
    pub top: Option<Line>,
    pub right: Option<Line>,
    pub bottom: Option<Line>,
    pub left: Option<Line>,
    pub diagonal: Option<Line>,
    pub indent: u8,
    pub rotate: i16,
    pub vertical: bool,
    pub shrink: bool,
    pub double_underline: bool,
}

impl Extra {
    pub fn is_empty(&self) -> bool {
        *self == Extra::default()
    }
}

/// Normalises a colour to `#RRGGBB`.
pub fn normalize_color(s: &str) -> Option<String> {
    let t = s.trim();
    let named = match t.to_ascii_lowercase().as_str() {
        "black" => Some("#000000"),
        "white" => Some("#FFFFFF"),
        "red" => Some("#FF0000"),
        "green" => Some("#008000"),
        "blue" => Some("#0000FF"),
        "yellow" => Some("#FFFF00"),
        "gray" | "grey" => Some("#808080"),
        "orange" => Some("#FFA500"),
        "purple" => Some("#800080"),
        _ => None,
    };
    if let Some(n) = named {
        return Some(n.to_string());
    }
    let hex = t.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match hex.len() {
        3 => Some(format!(
            "#{}",
            hex.chars()
                .flat_map(|c| [c, c])
                .collect::<String>()
                .to_ascii_uppercase()
        )),
        6 => Some(format!("#{}", hex.to_ascii_uppercase())),
        8 => Some(format!("#{}", hex[..6].to_ascii_uppercase())),
        _ => None,
    }
}

fn color_from_engine(c: &ic::Color, theme: &ic::Theme) -> Option<String> {
    match c {
        ic::Color::None => None,
        other => normalize_color(&other.to_rgb(theme)),
    }
}

fn color_to_engine(c: &Option<String>) -> ic::Color {
    match c {
        Some(s) => ic::Color::Rgb(s.clone()),
        None => ic::Color::None,
    }
}

impl CellStyle {
    /// Combines the engine's style with the side record.
    pub fn from_engine(style: &ic::Style, extra: Option<&Extra>, theme: &ic::Theme) -> CellStyle {
        let none = Extra::default();
        let ex = extra.unwrap_or(&none);
        let edge = |item: &Option<ic::BorderItem>, line: Option<Line>| -> Option<Edge> {
            item.as_ref().map(|b| Edge {
                line: line.unwrap_or_else(|| Line::from_engine(&b.style)),
                color: color_from_engine(&b.color, theme).unwrap_or_else(|| "#000000".into()),
            })
        };
        let (halign, valign, wrap) = match &style.alignment {
            Some(a) => (
                match a.horizontal {
                    ic::HorizontalAlignment::General => HAlign::General,
                    ic::HorizontalAlignment::Left => HAlign::Left,
                    ic::HorizontalAlignment::Center => HAlign::Center,
                    ic::HorizontalAlignment::Right => HAlign::Right,
                    ic::HorizontalAlignment::Justify => HAlign::Justify,
                    ic::HorizontalAlignment::Fill => HAlign::Fill,
                    ic::HorizontalAlignment::CenterContinuous => HAlign::CenterAcross,
                    ic::HorizontalAlignment::Distributed => HAlign::Distributed,
                },
                match a.vertical {
                    ic::VerticalAlignment::Top => VAlign::Top,
                    ic::VerticalAlignment::Center => VAlign::Middle,
                    ic::VerticalAlignment::Bottom => VAlign::Bottom,
                    ic::VerticalAlignment::Justify => VAlign::Justify,
                    ic::VerticalAlignment::Distributed => VAlign::Distributed,
                },
                a.wrap_text,
            ),
            None => (HAlign::General, VAlign::Bottom, false),
        };
        let diagonal = edge(&style.border.diagonal, ex.diagonal);
        CellStyle {
            bold: style.font.b,
            italic: style.font.i,
            underline: if !style.font.u {
                0
            } else if ex.double_underline {
                2
            } else {
                1
            },
            strike: style.font.strike,
            font: style.font.name.clone(),
            size: ex.size.map_or(style.font.sz as f64, |s| s as f64 / 100.0),
            color: color_from_engine(&style.font.color, theme),
            fill: color_from_engine(&style.fill.color, theme),
            halign,
            valign,
            wrap,
            shrink: ex.shrink,
            indent: ex.indent,
            rotate: ex.rotate,
            vertical: ex.vertical,
            format: if style.num_fmt.is_empty() {
                "general".into()
            } else {
                style.num_fmt.clone()
            },
            top: edge(&style.border.top, ex.top),
            right: edge(&style.border.right, ex.right),
            bottom: edge(&style.border.bottom, ex.bottom),
            left: edge(&style.border.left, ex.left),
            diag_up: if style.border.diagonal_up {
                diagonal.clone()
            } else {
                None
            },
            diag_down: if style.border.diagonal_down {
                diagonal
            } else {
                None
            },
            quote_prefix: style.quote_prefix,
        }
    }

    /// Splits into what the engine stores and what it cannot.
    pub fn to_engine(&self) -> (ic::Style, Extra) {
        let item = |e: &Option<Edge>| -> Option<ic::BorderItem> {
            e.as_ref().map(|e| ic::BorderItem {
                style: e.line.to_engine(),
                color: ic::Color::Rgb(e.color.clone()),
            })
        };
        let ext = |e: &Option<Edge>| {
            e.as_ref()
                .filter(|e| !e.line.engine_exact())
                .map(|e| e.line)
        };
        let default_align =
            self.halign == HAlign::General && self.valign == VAlign::Bottom && !self.wrap;
        let alignment = (!default_align).then(|| ic::Alignment {
            horizontal: match self.halign {
                HAlign::General => ic::HorizontalAlignment::General,
                HAlign::Left => ic::HorizontalAlignment::Left,
                HAlign::Center => ic::HorizontalAlignment::Center,
                HAlign::Right => ic::HorizontalAlignment::Right,
                HAlign::Justify => ic::HorizontalAlignment::Justify,
                HAlign::Fill => ic::HorizontalAlignment::Fill,
                HAlign::CenterAcross => ic::HorizontalAlignment::CenterContinuous,
                HAlign::Distributed => ic::HorizontalAlignment::Distributed,
            },
            vertical: match self.valign {
                VAlign::Top => ic::VerticalAlignment::Top,
                VAlign::Middle => ic::VerticalAlignment::Center,
                VAlign::Bottom => ic::VerticalAlignment::Bottom,
                VAlign::Justify => ic::VerticalAlignment::Justify,
                VAlign::Distributed => ic::VerticalAlignment::Distributed,
            },
            wrap_text: self.wrap,
        });
        let diagonal = self.diag_up.clone().or_else(|| self.diag_down.clone());
        let whole = (self.size.round() - self.size).abs() < 0.005;
        let style = ic::Style {
            alignment,
            num_fmt: self.format.clone(),
            fill: ic::Fill {
                color: color_to_engine(&self.fill),
            },
            font: ic::Font {
                strike: self.strike,
                u: self.underline > 0,
                b: self.bold,
                i: self.italic,
                sz: self.size.round().max(1.0) as i32,
                color: color_to_engine(&self.color),
                name: self.font.clone(),
                family: 2,
                scheme: ic::FontScheme::None,
            },
            border: ic::Border {
                diagonal_up: self.diag_up.is_some(),
                diagonal_down: self.diag_down.is_some(),
                left: item(&self.left),
                right: item(&self.right),
                top: item(&self.top),
                bottom: item(&self.bottom),
                diagonal: item(&diagonal),
            },
            quote_prefix: self.quote_prefix,
        };
        let extra = Extra {
            size: (!whole).then(|| (self.size * 100.0).round() as u32),
            top: ext(&self.top),
            right: ext(&self.right),
            bottom: ext(&self.bottom),
            left: ext(&self.left),
            diagonal: ext(&diagonal),
            indent: self.indent,
            rotate: self.rotate,
            vertical: self.vertical,
            shrink: self.shrink,
            double_underline: self.underline == 2,
        };
        (style, extra)
    }

    /// Font size in CSS pixels.
    pub fn size_px(&self) -> f64 {
        self.size * 96.0 / 72.0
    }
}

/// Engine style -> full style, where the engine's built-in default font
/// stands for the workbook's default font and size.
///
/// The engine falls back to its own default style in several places (a
/// freshly styled column, for one), so rather than fight it the default is
/// treated as a token: "the engine default" means "whatever this workbook's
/// default font is".
pub fn from_engine_with_default(
    style: &ic::Style,
    extra: Option<&Extra>,
    theme: &ic::Theme,
    font: &str,
    size: f64,
) -> CellStyle {
    let token = ic::Font::default();
    let mut s = CellStyle::from_engine(style, extra, theme);
    if style.font.name == token.name {
        s.font = font.to_string();
    } else if style.font.name == token.name.to_uppercase() {
        s.font = token.name.clone();
    }
    if extra.is_none_or(|e| e.size.is_none()) && style.font.sz == token.sz {
        s.size = size;
    }
    s
}

/// Inverse of [`from_engine_with_default`].
pub fn to_engine_with_default(s: &CellStyle, font: &str, size: f64) -> (ic::Style, Extra) {
    let token = ic::Font::default();
    let (mut style, mut extra) = s.to_engine();
    if s.font == font {
        style.font.name = token.name.clone();
    } else if s.font == token.name {
        // A font that really is called like the token.
        style.font.name = token.name.to_uppercase();
    }
    if (s.size - size).abs() < 0.004 {
        style.font.sz = token.sz;
        extra.size = None;
    } else if extra.size.is_none() && style.font.sz == token.sz {
        extra.size = Some((s.size * 100.0).round() as u32);
    }
    style.font.family = token.family;
    style.font.scheme = token.scheme;
    (style, extra)
}

/// One style property with its value: the unit a style rule is made of.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Decl {
    Bold(bool),
    Italic(bool),
    Underline(u8),
    Strike(bool),
    Font(String),
    /// Hundredths of a point.
    Size(u32),
    Color(Option<String>),
    Fill(Option<String>),
    Align(HAlign),
    VAlign(VAlign),
    Wrap(bool),
    Shrink(bool),
    Indent(u8),
    Rotate(i16),
    Vertical(bool),
    Format(String),
    Top(Option<Edge>),
    Right(Option<Edge>),
    Bottom(Option<Edge>),
    Left(Option<Edge>),
    DiagUp(Option<Edge>),
    DiagDown(Option<Edge>),
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Undoes [`quote`]; passes unquoted text through.
pub fn unquote(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        let mut out = String::new();
        let mut chars = t[1..t.len() - 1].chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        t.to_string()
    }
}

fn parse_bool(v: Option<&str>) -> Option<bool> {
    match v.map(|s| s.trim().to_ascii_lowercase()) {
        None => Some(true),
        Some(s) => match s.as_str() {
            "" | "yes" | "on" | "true" | "1" => Some(true),
            "no" | "off" | "false" | "0" | "none" => Some(false),
            _ => None,
        },
    }
}

fn parse_edge(v: &str) -> Result<Option<Edge>, String> {
    let v = v.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let mut line = None;
    let mut color = None;
    for tok in v.split_whitespace() {
        if let Some(c) = normalize_color(tok) {
            color = Some(c);
        } else if let Some(l) = Line::parse(tok) {
            line = Some(l);
        } else {
            return Err(format!("unknown border value '{tok}'"));
        }
    }
    Ok(Some(Edge {
        line: line.unwrap_or(Line::Thin),
        color: color.unwrap_or_else(|| "#000000".into()),
    }))
}

fn write_edge(e: &Option<Edge>) -> String {
    match e {
        None => "none".into(),
        Some(e) => format!("{} {}", e.line.name(), e.color),
    }
}

fn write_size(centi: u32) -> String {
    if centi % 100 == 0 {
        format!("{}", centi / 100)
    } else {
        let s = format!("{:.2}", centi as f64 / 100.0);
        s.trim_end_matches('0').to_string()
    }
}

impl Decl {
    /// Parses one declaration (`bold`, `fill: #FFEE00`, `border: thin #000`).
    /// Shorthands expand to several declarations.
    pub fn parse(name: &str, value: Option<&str>) -> Result<Vec<Decl>, String> {
        let name = name.trim().to_ascii_lowercase();
        let val = value.map(str::trim);
        let need = || {
            val.filter(|v| !v.is_empty())
                .ok_or_else(|| format!("'{name}' needs a value"))
        };
        let flag = || parse_bool(val).ok_or_else(|| format!("'{name}' expects yes or no"));
        let color = |v: &str| -> Result<Option<String>, String> {
            if v.eq_ignore_ascii_case("none") {
                Ok(None)
            } else {
                normalize_color(v)
                    .map(Some)
                    .ok_or_else(|| format!("bad colour '{v}'"))
            }
        };
        Ok(match name.as_str() {
            "bold" | "b" => vec![Decl::Bold(flag()?)],
            "italic" | "i" => vec![Decl::Italic(flag()?)],
            "strike" | "strikethrough" => vec![Decl::Strike(flag()?)],
            "underline" | "u" => vec![Decl::Underline(
                match val.map(|v| v.to_ascii_lowercase()).as_deref() {
                    Some("double") => 2,
                    other => {
                        if parse_bool(other).ok_or("'underline' expects yes, no or double")? {
                            1
                        } else {
                            0
                        }
                    }
                },
            )],
            "font" | "font-family" => vec![Decl::Font(unquote(need()?))],
            "size" | "font-size" => {
                let v = need()?.trim_end_matches("pt").trim();
                let f: f64 = v.parse().map_err(|_| format!("bad size '{v}'"))?;
                if !(1.0..=409.0).contains(&f) {
                    return Err(format!("size {f} out of range"));
                }
                vec![Decl::Size((f * 100.0).round() as u32)]
            }
            "color" | "colour" => vec![Decl::Color(color(need()?)?)],
            "fill" | "background" | "bg" => vec![Decl::Fill(color(need()?)?)],
            "align" | "text-align" => {
                let v = need()?;
                vec![Decl::Align(
                    HAlign::parse(v).ok_or_else(|| format!("bad align '{v}'"))?,
                )]
            }
            "valign" | "vertical-align" => {
                let v = need()?;
                vec![Decl::VAlign(
                    VAlign::parse(v).ok_or_else(|| format!("bad valign '{v}'"))?,
                )]
            }
            "wrap" => vec![Decl::Wrap(flag()?)],
            "shrink" => vec![Decl::Shrink(flag()?)],
            "vertical" | "tategaki" => vec![Decl::Vertical(flag()?)],
            "indent" => vec![Decl::Indent(
                need()?.parse().map_err(|_| "bad indent".to_string())?,
            )],
            "rotate" => {
                let v = need()?.trim_end_matches("deg").trim();
                let d: i16 = v.parse().map_err(|_| format!("bad rotate '{v}'"))?;
                if !(-90..=90).contains(&d) {
                    return Err("rotate must be between -90 and 90".into());
                }
                vec![Decl::Rotate(d)]
            }
            "format" | "number-format" => vec![Decl::Format(unquote(need()?))],
            "border" => {
                let e = parse_edge(need()?)?;
                vec![
                    Decl::Top(e.clone()),
                    Decl::Right(e.clone()),
                    Decl::Bottom(e.clone()),
                    Decl::Left(e),
                ]
            }
            "border-top" => vec![Decl::Top(parse_edge(need()?)?)],
            "border-right" => vec![Decl::Right(parse_edge(need()?)?)],
            "border-bottom" => vec![Decl::Bottom(parse_edge(need()?)?)],
            "border-left" => vec![Decl::Left(parse_edge(need()?)?)],
            "border-x" => {
                let e = parse_edge(need()?)?;
                vec![Decl::Left(e.clone()), Decl::Right(e)]
            }
            "border-y" => {
                let e = parse_edge(need()?)?;
                vec![Decl::Top(e.clone()), Decl::Bottom(e)]
            }
            "diagonal-up" => vec![Decl::DiagUp(parse_edge(need()?)?)],
            "diagonal-down" => vec![Decl::DiagDown(parse_edge(need()?)?)],
            _ => return Err(format!("unknown style property '{name}'")),
        })
    }

    pub fn write(&self) -> String {
        let flag = |name: &str, on: bool| {
            if on {
                name.to_string()
            } else {
                format!("{name}: no")
            }
        };
        let color = |c: &Option<String>| c.clone().unwrap_or_else(|| "none".into());
        match self {
            Decl::Bold(v) => flag("bold", *v),
            Decl::Italic(v) => flag("italic", *v),
            Decl::Strike(v) => flag("strike", *v),
            Decl::Underline(0) => "underline: no".into(),
            Decl::Underline(2) => "underline: double".into(),
            Decl::Underline(_) => "underline".into(),
            Decl::Font(f) => format!("font: {}", quote(f)),
            Decl::Size(s) => format!("size: {}", write_size(*s)),
            Decl::Color(c) => format!("color: {}", color(c)),
            Decl::Fill(c) => format!("fill: {}", color(c)),
            Decl::Align(a) => format!("align: {}", a.name()),
            Decl::VAlign(a) => format!("valign: {}", a.name()),
            Decl::Wrap(v) => flag("wrap", *v),
            Decl::Shrink(v) => flag("shrink", *v),
            Decl::Vertical(v) => flag("vertical", *v),
            Decl::Indent(n) => format!("indent: {n}"),
            Decl::Rotate(d) => format!("rotate: {d}"),
            Decl::Format(f) => format!("format: {}", quote(f)),
            Decl::Top(e) => format!("border-top: {}", write_edge(e)),
            Decl::Right(e) => format!("border-right: {}", write_edge(e)),
            Decl::Bottom(e) => format!("border-bottom: {}", write_edge(e)),
            Decl::Left(e) => format!("border-left: {}", write_edge(e)),
            Decl::DiagUp(e) => format!("diagonal-up: {}", write_edge(e)),
            Decl::DiagDown(e) => format!("diagonal-down: {}", write_edge(e)),
        }
    }

    pub fn apply(&self, s: &mut CellStyle) {
        match self {
            Decl::Bold(v) => s.bold = *v,
            Decl::Italic(v) => s.italic = *v,
            Decl::Underline(v) => s.underline = *v,
            Decl::Strike(v) => s.strike = *v,
            Decl::Font(v) => s.font = v.clone(),
            Decl::Size(v) => s.size = *v as f64 / 100.0,
            Decl::Color(v) => s.color = v.clone(),
            Decl::Fill(v) => s.fill = v.clone(),
            Decl::Align(v) => s.halign = *v,
            Decl::VAlign(v) => s.valign = *v,
            Decl::Wrap(v) => s.wrap = *v,
            Decl::Shrink(v) => s.shrink = *v,
            Decl::Indent(v) => s.indent = *v,
            Decl::Rotate(v) => s.rotate = *v,
            Decl::Vertical(v) => s.vertical = *v,
            Decl::Format(v) => s.format = v.clone(),
            Decl::Top(v) => s.top = v.clone(),
            Decl::Right(v) => s.right = v.clone(),
            Decl::Bottom(v) => s.bottom = v.clone(),
            Decl::Left(v) => s.left = v.clone(),
            Decl::DiagUp(v) => s.diag_up = v.clone(),
            Decl::DiagDown(v) => s.diag_down = v.clone(),
        }
    }

    /// Sort key that keeps related properties together when written.
    fn order(&self) -> u8 {
        match self {
            Decl::Font(_) => 0,
            Decl::Size(_) => 1,
            Decl::Bold(_) => 2,
            Decl::Italic(_) => 3,
            Decl::Underline(_) => 4,
            Decl::Strike(_) => 5,
            Decl::Color(_) => 6,
            Decl::Fill(_) => 7,
            Decl::Align(_) => 8,
            Decl::VAlign(_) => 9,
            Decl::Wrap(_) => 10,
            Decl::Shrink(_) => 11,
            Decl::Indent(_) => 12,
            Decl::Rotate(_) => 13,
            Decl::Vertical(_) => 14,
            Decl::Format(_) => 15,
            Decl::Top(_) => 16,
            Decl::Right(_) => 17,
            Decl::Bottom(_) => 18,
            Decl::Left(_) => 19,
            Decl::DiagUp(_) => 20,
            Decl::DiagDown(_) => 21,
        }
    }
}

/// The declarations that turn `base` into `style`.
pub fn diff(base: &CellStyle, s: &CellStyle) -> Vec<Decl> {
    let mut out = Vec::new();
    macro_rules! field {
        ($f:ident, $d:expr) => {
            if base.$f != s.$f {
                out.push($d);
            }
        };
    }
    field!(font, Decl::Font(s.font.clone()));
    if (base.size - s.size).abs() > 0.004 {
        out.push(Decl::Size((s.size * 100.0).round() as u32));
    }
    field!(bold, Decl::Bold(s.bold));
    field!(italic, Decl::Italic(s.italic));
    field!(underline, Decl::Underline(s.underline));
    field!(strike, Decl::Strike(s.strike));
    field!(color, Decl::Color(s.color.clone()));
    field!(fill, Decl::Fill(s.fill.clone()));
    field!(halign, Decl::Align(s.halign));
    field!(valign, Decl::VAlign(s.valign));
    field!(wrap, Decl::Wrap(s.wrap));
    field!(shrink, Decl::Shrink(s.shrink));
    field!(indent, Decl::Indent(s.indent));
    field!(rotate, Decl::Rotate(s.rotate));
    field!(vertical, Decl::Vertical(s.vertical));
    field!(format, Decl::Format(s.format.clone()));
    field!(top, Decl::Top(s.top.clone()));
    field!(right, Decl::Right(s.right.clone()));
    field!(bottom, Decl::Bottom(s.bottom.clone()));
    field!(left, Decl::Left(s.left.clone()));
    field!(diag_up, Decl::DiagUp(s.diag_up.clone()));
    field!(diag_down, Decl::DiagDown(s.diag_down.clone()));
    out
}

/// Parses the body of a rule: `bold; fill: #EEE; format: "0.0;[Red]-0.0"`.
pub fn parse_decls(body: &str) -> Result<Vec<Decl>, String> {
    let mut out = Vec::new();
    for part in split_outside_quotes(body, ';') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let (name, value) = match split_once_outside_quotes(part, ':') {
            Some((n, v)) => (n, Some(v)),
            None => (part, None),
        };
        out.extend(Decl::parse(name, value)?);
    }
    Ok(out)
}

/// Writes declarations, folding four equal borders into `border:`.
pub fn write_decls(decls: &[Decl]) -> String {
    let mut decls: Vec<Decl> = decls.to_vec();
    decls.sort_by_key(|d| d.order());
    let mut parts = Vec::new();
    let sides: Vec<&Option<Edge>> = decls
        .iter()
        .filter_map(|d| match d {
            Decl::Top(e) | Decl::Right(e) | Decl::Bottom(e) | Decl::Left(e) => Some(e),
            _ => None,
        })
        .collect();
    let all_four = sides.len() == 4 && sides.iter().all(|e| *e == sides[0]);
    let mut wrote_border = false;
    for d in &decls {
        match d {
            Decl::Top(e) | Decl::Right(e) | Decl::Bottom(e) | Decl::Left(e) if all_four => {
                if !wrote_border {
                    parts.push(format!("border: {}", write_edge(e)));
                    wrote_border = true;
                }
            }
            _ => parts.push(d.write()),
        }
    }
    parts.join("; ")
}

/// Splits on `sep` wherever it is not inside double quotes.
pub fn split_outside_quotes(s: &str, sep: char) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_quote = false;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_quote => escaped = true,
            '"' => in_quote = !in_quote,
            c if c == sep && !in_quote => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out
}

pub fn split_once_outside_quotes(s: &str, sep: char) -> Option<(&str, &str)> {
    let mut in_quote = false;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if in_quote => escaped = true,
            '"' => in_quote = !in_quote,
            c if c == sep && !in_quote => return Some((&s[..i], &s[i + c.len_utf8()..])),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decl_round_trip() {
        let src = "font: \"MS PGothic\"; size: 10.5; bold; italic: no; underline: double; color: #FF0000; fill: none; \
                   align: center; valign: middle; wrap; shrink; indent: 2; rotate: -45; vertical; \
                   format: \"#,##0;[Red]-#,##0\"; border-top: hair #000000; border-left: dash-dot #112233; \
                   diagonal-up: thin #000000";
        let decls = parse_decls(src).unwrap();
        let again = parse_decls(&write_decls(&decls)).unwrap();
        let mut a = decls.clone();
        let mut b = again;
        a.sort();
        b.sort();
        assert_eq!(a, b);
    }

    #[test]
    fn border_shorthand() {
        let decls = parse_decls("border: thin #000").unwrap();
        assert_eq!(decls.len(), 4);
        assert_eq!(write_decls(&decls), "border: thin #000000");
        let mut mixed = decls;
        mixed[0] = Decl::Top(None);
        assert!(write_decls(&mixed).contains("border-top: none"));
    }

    #[test]
    fn format_with_quotes_and_semicolons() {
        let decls = parse_decls(r##"format: "\"¥\"#,##0;[Red]\"¥\"-#,##0""##).unwrap();
        assert_eq!(
            decls,
            vec![Decl::Format("\"¥\"#,##0;[Red]\"¥\"-#,##0".into())]
        );
        assert_eq!(parse_decls(&write_decls(&decls)).unwrap(), decls);
    }

    #[test]
    fn engine_round_trip_keeps_extras() {
        let mut s = CellStyle::default();
        s.size = 10.5;
        s.top = Some(Edge::new(Line::Hair, "#000"));
        s.left = Some(Edge::new(Line::Dashed, "#333333"));
        s.bottom = Some(Edge::new(Line::Double, "#000"));
        s.vertical = true;
        s.shrink = true;
        s.indent = 1;
        s.underline = 2;
        s.halign = HAlign::Distributed;
        s.valign = VAlign::Middle;
        s.fill = Some("#FFF2CC".into());
        let (engine, extra) = s.to_engine();
        assert!(!extra.is_empty());
        let back = CellStyle::from_engine(&engine, Some(&extra), &ic::Theme::default());
        assert_eq!(back, s);
    }

    #[test]
    fn diff_and_apply() {
        let base = CellStyle::default();
        let mut s = base.clone();
        s.bold = true;
        s.fill = Some("#FFFF00".into());
        s.right = Some(Edge::new(Line::Thin, "#000000"));
        let d = diff(&base, &s);
        let mut rebuilt = base.clone();
        for decl in &d {
            decl.apply(&mut rebuilt);
        }
        assert_eq!(rebuilt, s);
        assert!(diff(&s, &s).is_empty());
    }

    #[test]
    fn colors() {
        assert_eq!(normalize_color("#abc").as_deref(), Some("#AABBCC"));
        assert_eq!(normalize_color("red").as_deref(), Some("#FF0000"));
        assert_eq!(normalize_color("#12345"), None);
    }
}
