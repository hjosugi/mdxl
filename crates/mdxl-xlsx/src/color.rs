//! Colours: theme palette, the legacy indexed palette and tints.

use crate::xml::{self, Node};

pub type Rgb = (u8, u8, u8);

pub fn parse_hex(s: &str) -> Option<Rgb> {
    let s = s.trim().trim_start_matches('#');
    // ARGB carries the alpha first; it is ignored (writers disagree on it).
    let s = match s.len() {
        8 => &s[2..],
        6 => s,
        _ => return None,
    };
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

pub fn to_hex(c: Rgb) -> String {
    format!("#{:02X}{:02X}{:02X}", c.0, c.1, c.2)
}

/// The 64 colours of the default indexed palette.
const INDEXED: [u32; 64] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x000000,
    0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0xFFFF00, 0xFF00FF, 0x00FFFF, 0x800000, 0x008000,
    0x000080, 0x808000, 0x800080, 0x008080, 0xC0C0C0, 0x808080, 0x9999FF, 0x993366, 0xFFFFCC,
    0xCCFFFF, 0x660066, 0xFF8080, 0x0066CC, 0xCCCCFF, 0x000080, 0xFF00FF, 0xFFFF00, 0x00FFFF,
    0x800080, 0x800000, 0x008080, 0x0000FF, 0x00CCFF, 0xCCFFFF, 0xCCFFCC, 0xFFFF99, 0x99CCFF,
    0xFF99CC, 0xCC99FF, 0xFFCC99, 0x3366FF, 0x33CCCC, 0x99CC00, 0xFFCC00, 0xFF9900, 0xFF6600,
    0x666699, 0x969696, 0x003366, 0x339966, 0x003300, 0x333300, 0x993300, 0x993366, 0x333399,
    0x333333,
];

fn rgb_of(v: u32) -> Rgb {
    ((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn to_hls(c: Rgb) -> (f64, f64, f64) {
    let (r, g, b) = (c.0 as f64 / 255.0, c.1 as f64 / 255.0, c.2 as f64 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if (max - min).abs() < 1e-12 {
        return (0.0, l, 0.0);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, l, s)
}

fn from_hls(h: f64, l: f64, s: f64) -> Rgb {
    let to8 = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    if s <= 0.0 {
        return (to8(l), to8(l), to8(l));
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (
        to8(hue(h + 1.0 / 3.0)),
        to8(hue(h)),
        to8(hue(h - 1.0 / 3.0)),
    )
}

/// SpreadsheetML `tint`: negative darkens, positive lightens, by scaling the
/// luminance in HLS space.
pub fn apply_tint(c: Rgb, tint: f64) -> Rgb {
    if !tint.is_finite() || tint == 0.0 {
        return c;
    }
    let tint = tint.clamp(-1.0, 1.0);
    let (h, l, s) = to_hls(c);
    let l = if tint < 0.0 {
        l * (1.0 + tint)
    } else {
        l * (1.0 - tint) + tint
    };
    from_hls(h, l, s)
}

/// `over` drawn on `base` with the given opacity.
pub fn blend(base: Rgb, over: Rgb, amount: f64) -> Rgb {
    let mix = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * amount.clamp(0.0, 1.0)).round();
    (
        mix(base.0, over.0) as u8,
        mix(base.1, over.1) as u8,
        mix(base.2, over.2) as u8,
    )
}

/// A workbook's colour scheme.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// dk1, lt1, dk2, lt2, accent1..6, hlink, folHlink: the order of `a:clrScheme`.
    scheme: [Rgb; 12],
    /// Palette overrides from `styles.xml`.
    pub indexed: Vec<Rgb>,
}

impl Default for Theme {
    /// The Office 2013-2022 theme, which is what a workbook without a theme
    /// part is rendered with.
    fn default() -> Self {
        Theme {
            scheme: [
                0x000000, 0xFFFFFF, 0x44546A, 0xE7E6E6, 0x4472C4, 0xED7D31, 0xA5A5A5, 0xFFC000,
                0x5B9BD5, 0x70AD47, 0x0563C1, 0x954F72,
            ]
            .map(rgb_of),
            indexed: Vec::new(),
        }
    }
}

const SCHEME_NAMES: [&str; 12] = [
    "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

impl Theme {
    /// Reads `xl/theme/theme1.xml`. Anything unreadable keeps the default.
    pub fn parse(text: &str) -> Theme {
        let mut theme = Theme::default();
        let Ok(doc) = xml::parse(text) else {
            return theme;
        };
        let Some(scheme) = xml::descendant(doc.root_element(), "clrScheme") else {
            return theme;
        };
        for (i, name) in SCHEME_NAMES.iter().enumerate() {
            let Some(slot) = xml::child(scheme, name) else {
                continue;
            };
            let color = xml::child(slot, "srgbClr")
                .and_then(|n| n.attribute("val"))
                .or_else(|| xml::child(slot, "sysClr").and_then(|n| n.attribute("lastClr")))
                .and_then(parse_hex);
            if let Some(c) = color {
                theme.scheme[i] = c;
            }
        }
        theme
    }

    /// SpreadsheetML `theme="n"`: light and dark are swapped pairwise
    /// relative to the scheme order.
    pub fn by_index(&self, index: u32) -> Option<Rgb> {
        let slot = match index {
            0 => 1,
            1 => 0,
            2 => 3,
            3 => 2,
            n @ 4..=11 => n as usize,
            _ => return None,
        };
        Some(self.scheme[slot])
    }

    /// DrawingML `schemeClr val="..."`.
    pub fn by_name(&self, name: &str) -> Option<Rgb> {
        let name = match name {
            "tx1" => "dk1",
            "bg1" => "lt1",
            "tx2" => "dk2",
            "bg2" => "lt2",
            other => other,
        };
        SCHEME_NAMES
            .iter()
            .position(|n| *n == name)
            .map(|i| self.scheme[i])
    }

    pub fn indexed(&self, index: u32) -> Option<Rgb> {
        match index {
            // System foreground / background.
            64 => Some((0, 0, 0)),
            65 => Some((255, 255, 255)),
            n => self
                .indexed
                .get(n as usize)
                .copied()
                .or_else(|| INDEXED.get(n as usize).map(|v| rgb_of(*v))),
        }
    }

    /// A SpreadsheetML colour element (`<color>`, `<fgColor>`, `<tabColor>`):
    /// `rgb`, `theme` + `tint` or `indexed`. `None` for automatic.
    pub fn sheet_color(&self, node: Node) -> Option<Rgb> {
        let tint = node
            .attribute("tint")
            .and_then(|t| t.parse::<f64>().ok())
            .unwrap_or(0.0);
        let base = if let Some(rgb) = node.attribute("rgb") {
            parse_hex(rgb)
        } else if let Some(t) = node.attribute("theme") {
            self.by_index(t.parse().ok()?)
        } else if let Some(i) = node.attribute("indexed") {
            self.indexed(i.parse().ok()?)
        } else {
            None
        }?;
        Some(apply_tint(base, tint))
    }

    /// A DrawingML colour choice (`a:srgbClr`, `a:schemeClr`, `a:sysClr`,
    /// `a:prstClr`) with its modifiers. Returns the colour and its opacity.
    pub fn drawing_color(&self, node: Node) -> Option<(Rgb, f64)> {
        let base = match node.tag_name().name() {
            "srgbClr" => parse_hex(node.attribute("val")?)?,
            "schemeClr" => self.by_name(node.attribute("val")?)?,
            "sysClr" => parse_hex(node.attribute("lastClr")?)?,
            "prstClr" => preset_color(node.attribute("val")?)?,
            "scrgbClr" => {
                let ch = |n: &str| {
                    let v: f64 = node
                        .attribute(n)
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0.0);
                    (v / 100_000.0 * 255.0).round().clamp(0.0, 255.0) as u8
                };
                (ch("r"), ch("g"), ch("b"))
            }
            _ => return None,
        };
        let mut c = base;
        let mut alpha = 1.0;
        for m in node.children().filter(|n| n.is_element()) {
            let v = m
                .attribute("val")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(100_000.0)
                / 100_000.0;
            match m.tag_name().name() {
                "alpha" => alpha = v.clamp(0.0, 1.0),
                "lumMod" => {
                    let (h, l, s) = to_hls(c);
                    c = from_hls(h, (l * v).clamp(0.0, 1.0), s);
                }
                "lumOff" => {
                    let (h, l, s) = to_hls(c);
                    c = from_hls(h, (l + v).clamp(0.0, 1.0), s);
                }
                "tint" => c = blend((255, 255, 255), c, v),
                "shade" => c = blend((0, 0, 0), c, v),
                _ => {}
            }
        }
        Some((c, alpha))
    }
}

fn preset_color(name: &str) -> Option<Rgb> {
    Some(rgb_of(match name {
        "black" => 0x000000,
        "white" => 0xFFFFFF,
        "red" => 0xFF0000,
        "green" => 0x008000,
        "blue" => 0x0000FF,
        "yellow" => 0xFFFF00,
        "gray" | "grey" => 0x808080,
        "ltGray" | "lightGray" => 0xD3D3D3,
        "dkGray" | "darkGray" => 0xA9A9A9,
        "orange" => 0xFFA500,
        "cyan" | "aqua" => 0x00FFFF,
        "magenta" | "fuchsia" => 0xFF00FF,
        _ => return None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Excel's own rounding inside the HLS conversion is not documented;
    /// the swatches it shows are matched to within two levels per channel.
    fn near(a: Rgb, hex: &str) -> bool {
        let b = parse_hex(hex).unwrap();
        (a.0 as i32 - b.0 as i32).abs() <= 2
            && (a.1 as i32 - b.1 as i32).abs() <= 2
            && (a.2 as i32 - b.2 as i32).abs() <= 2
    }

    #[test]
    fn hex() {
        assert_eq!(parse_hex("FF1F4E78"), Some((0x1F, 0x4E, 0x78)));
        assert_eq!(parse_hex("#ffee00"), Some((0xFF, 0xEE, 0x00)));
        assert_eq!(parse_hex("xyz"), None);
        assert_eq!(to_hex((1, 2, 255)), "#0102FF");
    }

    #[test]
    fn tints_match_excel_swatches() {
        let accent1 = (0x44, 0x72, 0xC4);
        // "Blue, Accent 1" lighter 80 / 60 / 40 %, darker 25 / 50 %.
        assert!(near(apply_tint(accent1, 0.799_981_688_894_314_4), "D9E1F2"));
        assert!(near(apply_tint(accent1, 0.599_993_896_298_104_8), "B4C6E7"));
        assert!(near(apply_tint(accent1, 0.399_975_585_192_419_2), "8EA9DB"));
        assert!(near(apply_tint(accent1, -0.249_977_111_117_893), "305496"));
        assert!(near(apply_tint(accent1, -0.499_984_740_745_262), "203764"));
        // "White, Background 1" darker 5 / 15 / 50 %.
        let white = (255, 255, 255);
        assert!(near(
            apply_tint(white, -0.049_989_318_521_683_403),
            "F2F2F2"
        ));
        assert!(near(apply_tint(white, -0.149_998_474_074_526_2), "D9D9D9"));
        assert!(near(apply_tint(white, -0.499_984_740_745_262), "808080"));
        assert_eq!(apply_tint(accent1, 0.0), accent1);
    }

    #[test]
    fn theme_indices_swap_light_and_dark() {
        let t = Theme::default();
        assert_eq!(t.by_index(0), Some((255, 255, 255)));
        assert_eq!(t.by_index(1), Some((0, 0, 0)));
        assert_eq!(t.by_index(4), Some((0x44, 0x72, 0xC4)));
        assert_eq!(t.by_name("tx1"), Some((0, 0, 0)));
        assert_eq!(t.by_name("accent2"), Some((0xED, 0x7D, 0x31)));
        assert_eq!(t.indexed(2), Some((255, 0, 0)));
        assert_eq!(t.indexed(64), Some((0, 0, 0)));
        assert_eq!(t.indexed(200), None);
    }

    #[test]
    fn theme_part_is_read() {
        let text = r#"<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:themeElements><a:clrScheme name="x"><a:dk1><a:sysClr val="windowText" lastClr="111111"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FEFEFE"/></a:lt1><a:accent1><a:srgbClr val="123456"/></a:accent1></a:clrScheme></a:themeElements></a:theme>"#;
        let t = Theme::parse(text);
        assert_eq!(t.by_index(1), Some((0x11, 0x11, 0x11)));
        assert_eq!(t.by_index(0), Some((0xFE, 0xFE, 0xFE)));
        assert_eq!(t.by_index(4), Some((0x12, 0x34, 0x56)));
        // Untouched slots keep the Office defaults.
        assert_eq!(t.by_index(5), Some((0xED, 0x7D, 0x31)));
        assert_eq!(Theme::parse("not xml"), Theme::default());
    }

    #[test]
    fn sheet_and_drawing_colours() {
        let t = Theme::default();
        let doc = xml::parse(
            r#"<r xmlns:a="a"><color theme="0" tint="-0.249977111117893"/><color rgb="FF00B050"/><color indexed="10"/><color auto="1"/><a:schemeClr val="accent1"><a:lumMod val="75000"/></a:schemeClr><a:srgbClr val="FF0000"><a:alpha val="50000"/></a:srgbClr></r>"#,
        )
        .unwrap();
        let kids: Vec<Node> = doc
            .root_element()
            .children()
            .filter(|n| n.is_element())
            .collect();
        assert!(near(t.sheet_color(kids[0]).unwrap(), "BFBFBF"));
        assert_eq!(t.sheet_color(kids[1]), Some((0, 0xB0, 0x50)));
        assert_eq!(t.sheet_color(kids[2]), Some((255, 0, 0)));
        assert_eq!(t.sheet_color(kids[3]), None);
        let (c, a) = t.drawing_color(kids[4]).unwrap();
        assert!(near(c, "2F5597"), "{c:?}");
        assert_eq!(a, 1.0);
        assert_eq!(t.drawing_color(kids[5]), Some(((255, 0, 0), 0.5)));
    }
}
