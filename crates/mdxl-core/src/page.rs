//! Page setup: paper, orientation, margins, scaling, headers and footers.

/// Paper sizes in millimetres (portrait).
pub const PAPERS: &[(&str, f64, f64, u8)] = &[
    // name, width, height, OOXML paperSize code
    ("Letter", 215.9, 279.4, 1),
    ("Tabloid", 279.4, 431.8, 3),
    ("Legal", 215.9, 355.6, 5),
    ("Executive", 184.15, 266.7, 7),
    ("A3", 297.0, 420.0, 8),
    ("A4", 210.0, 297.0, 9),
    ("A5", 148.0, 210.0, 11),
    ("B4", 257.0, 364.0, 12),
    ("B5", 182.0, 257.0, 13),
    ("A2", 420.0, 594.0, 66),
    ("A6", 105.0, 148.0, 70),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Paper {
    pub name: String,
    pub width: f64,
    pub height: f64,
}

impl Paper {
    pub fn a4() -> Paper {
        Paper {
            name: "A4".into(),
            width: 210.0,
            height: 297.0,
        }
    }

    pub fn by_name(name: &str) -> Option<Paper> {
        PAPERS
            .iter()
            .find(|p| p.0.eq_ignore_ascii_case(name))
            .map(|p| Paper {
                name: p.0.to_string(),
                width: p.1,
                height: p.2,
            })
    }

    pub fn by_code(code: u32) -> Option<Paper> {
        PAPERS.iter().find(|p| p.3 as u32 == code).map(|p| Paper {
            name: p.0.to_string(),
            width: p.1,
            height: p.2,
        })
    }

    /// OOXML `paperSize` code, when the size is a standard one.
    pub fn code(&self) -> Option<u8> {
        PAPERS
            .iter()
            .find(|p| p.0.eq_ignore_ascii_case(&self.name))
            .map(|p| p.3)
    }

    /// `A4`, or `210x297mm` for a custom size.
    fn parse(s: &str) -> Option<Paper> {
        if let Some(p) = Paper::by_name(s) {
            return Some(p);
        }
        let body = s.to_ascii_lowercase();
        let (w, h) = body.split_once('x')?;
        let h_mm = parse_length(h)?;
        let w_mm = if w.chars().all(|c| c.is_ascii_digit() || c == '.') {
            // `210x297mm`: the unit applies to both numbers.
            let unit: String = h
                .chars()
                .skip_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            parse_length(&format!("{w}{unit}"))?
        } else {
            parse_length(w)?
        };
        Some(Paper {
            name: format!("{}x{}mm", fmt_num(w_mm), fmt_num(h_mm)),
            width: w_mm,
            height: h_mm,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scale {
    /// Percentage of normal size (10..=400).
    Percent(f64),
    /// Fit to this many pages wide/tall; 0 leaves that direction free.
    Fit { wide: u32, tall: u32 },
}

/// Page settings. Every field is optional so a sheet can override just part of
/// the book-level setup.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageSetup {
    pub paper: Option<Paper>,
    pub landscape: Option<bool>,
    /// Top, right, bottom, left in millimetres.
    pub margin: Option<[f64; 4]>,
    pub header_margin: Option<f64>,
    pub footer_margin: Option<f64>,
    /// Excel header code: `&L left &C centre &R right`, `&P` page, `&N` pages,
    /// `&D` date, `&T` time, `&A` sheet name, `&F` file name.
    pub header: Option<String>,
    pub footer: Option<String>,
    pub scale: Option<Scale>,
    pub center_h: Option<bool>,
    pub center_v: Option<bool>,
    pub print_gridlines: Option<bool>,
    pub print_headings: Option<bool>,
}

/// Parses `20mm`, `2cm`, `0.75in`, `36pt`, `96px`; bare numbers are millimetres.
pub fn parse_length(s: &str) -> Option<f64> {
    let s = s.trim().to_ascii_lowercase();
    let split = s
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(s.len());
    let v: f64 = s[..split].parse().ok()?;
    let mm = match s[split..].trim() {
        "" | "mm" => v,
        "cm" => v * 10.0,
        "in" | "inch" => v * 25.4,
        "pt" => v * 25.4 / 72.0,
        "px" => v * 25.4 / 96.0,
        _ => return None,
    };
    (mm.is_finite() && mm >= 0.0).then_some(mm)
}

fn fmt_num(v: f64) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() {
        "0".into()
    } else {
        s.to_string()
    }
}

fn on_off(v: bool) -> String {
    (if v { "on" } else { "off" }).to_string()
}

fn parse_on_off(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "on" | "yes" | "true" | "1" => Some(true),
        "off" | "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

pub const PAGE_KEYS: &[&str] = &[
    "page",
    "margin",
    "header-margin",
    "footer-margin",
    "header",
    "footer",
    "scale",
    "center",
    "print-gridlines",
    "print-headings",
];

impl PageSetup {
    pub fn is_empty(&self) -> bool {
        *self == PageSetup::default()
    }

    /// Applies one `key: value` setting. Returns false when the key is not a page setting.
    pub fn set(&mut self, key: &str, value: &str) -> Result<bool, String> {
        let v = value.trim();
        match key {
            "page" => {
                for tok in v.split_whitespace() {
                    match tok.to_ascii_lowercase().as_str() {
                        "landscape" => self.landscape = Some(true),
                        "portrait" => self.landscape = Some(false),
                        _ => {
                            self.paper = Some(
                                Paper::parse(tok)
                                    .ok_or_else(|| format!("unknown paper '{tok}'"))?,
                            )
                        }
                    }
                }
            }
            "margin" => {
                let vals: Option<Vec<f64>> = v.split_whitespace().map(parse_length).collect();
                let vals = vals.ok_or_else(|| format!("bad margin '{v}'"))?;
                self.margin = Some(match vals.as_slice() {
                    [a] => [*a; 4],
                    [a, b] => [*a, *b, *a, *b],
                    [a, b, c] => [*a, *b, *c, *b],
                    [a, b, c, d] => [*a, *b, *c, *d],
                    _ => return Err(format!("bad margin '{v}'")),
                });
            }
            "header-margin" => {
                self.header_margin = Some(parse_length(v).ok_or("bad header-margin")?)
            }
            "footer-margin" => {
                self.footer_margin = Some(parse_length(v).ok_or("bad footer-margin")?)
            }
            "header" => self.header = Some(v.to_string()),
            "footer" => self.footer = Some(v.to_string()),
            "scale" => {
                let l = v.to_ascii_lowercase();
                self.scale = Some(if let Some(p) = l.strip_suffix('%') {
                    let p: f64 = p.trim().parse().map_err(|_| format!("bad scale '{v}'"))?;
                    Scale::Percent(p.clamp(10.0, 400.0))
                } else if l == "fit-width" {
                    Scale::Fit { wide: 1, tall: 0 }
                } else if l == "fit-height" {
                    Scale::Fit { wide: 0, tall: 1 }
                } else if l == "fit-page" || l == "fit" {
                    Scale::Fit { wide: 1, tall: 1 }
                } else if let Some(rest) = l.strip_prefix("fit ") {
                    let (w, t) = rest
                        .trim()
                        .split_once('x')
                        .ok_or_else(|| format!("bad scale '{v}'"))?;
                    Scale::Fit {
                        wide: w.trim().parse().map_err(|_| format!("bad scale '{v}'"))?,
                        tall: t.trim().parse().map_err(|_| format!("bad scale '{v}'"))?,
                    }
                } else {
                    return Err(format!("bad scale '{v}'"));
                });
            }
            "center" => {
                let l = v.to_ascii_lowercase();
                self.center_h = Some(l.contains("horizontal") || l.contains("both"));
                self.center_v = Some(l.contains("vertical") || l.contains("both"));
            }
            "print-gridlines" => {
                self.print_gridlines = Some(parse_on_off(v).ok_or("expected on or off")?)
            }
            "print-headings" => {
                self.print_headings = Some(parse_on_off(v).ok_or("expected on or off")?)
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The settings as `key: value` pairs, in a stable order.
    pub fn pairs(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut page = Vec::new();
        if let Some(p) = &self.paper {
            page.push(p.name.clone());
        }
        if let Some(l) = self.landscape {
            page.push((if l { "landscape" } else { "portrait" }).to_string());
        }
        if !page.is_empty() {
            out.push(("page".to_string(), page.join(" ")));
        }
        if let Some(m) = self.margin {
            let [t, r, b, l] = m;
            let f = |v: f64| format!("{}mm", fmt_num(v));
            let text = if t == r && r == b && b == l {
                f(t)
            } else if t == b && r == l {
                format!("{} {}", f(t), f(r))
            } else {
                format!("{} {} {} {}", f(t), f(r), f(b), f(l))
            };
            out.push(("margin".to_string(), text));
        }
        if let Some(v) = self.header_margin {
            out.push(("header-margin".into(), format!("{}mm", fmt_num(v))));
        }
        if let Some(v) = self.footer_margin {
            out.push(("footer-margin".into(), format!("{}mm", fmt_num(v))));
        }
        if let Some(v) = &self.header {
            out.push(("header".into(), v.clone()));
        }
        if let Some(v) = &self.footer {
            out.push(("footer".into(), v.clone()));
        }
        match self.scale {
            Some(Scale::Percent(p)) => out.push(("scale".into(), format!("{}%", fmt_num(p)))),
            Some(Scale::Fit { wide: 1, tall: 0 }) => out.push(("scale".into(), "fit-width".into())),
            Some(Scale::Fit { wide: 0, tall: 1 }) => {
                out.push(("scale".into(), "fit-height".into()))
            }
            Some(Scale::Fit { wide: 1, tall: 1 }) => out.push(("scale".into(), "fit-page".into())),
            Some(Scale::Fit { wide, tall }) => {
                out.push(("scale".into(), format!("fit {wide}x{tall}")))
            }
            None => {}
        }
        if self.center_h.is_some() || self.center_v.is_some() {
            let text = match (
                self.center_h.unwrap_or(false),
                self.center_v.unwrap_or(false),
            ) {
                (true, true) => "both",
                (true, false) => "horizontal",
                (false, true) => "vertical",
                (false, false) => "none",
            };
            out.push(("center".into(), text.into()));
        }
        if let Some(v) = self.print_gridlines {
            out.push(("print-gridlines".into(), on_off(v)));
        }
        if let Some(v) = self.print_headings {
            out.push(("print-headings".into(), on_off(v)));
        }
        out
    }

    /// `self` with every unset field taken from `base`.
    pub fn over(&self, base: &PageSetup) -> PageSetup {
        PageSetup {
            paper: self.paper.clone().or_else(|| base.paper.clone()),
            landscape: self.landscape.or(base.landscape),
            margin: self.margin.or(base.margin),
            header_margin: self.header_margin.or(base.header_margin),
            footer_margin: self.footer_margin.or(base.footer_margin),
            header: self.header.clone().or_else(|| base.header.clone()),
            footer: self.footer.clone().or_else(|| base.footer.clone()),
            scale: self.scale.or(base.scale),
            center_h: self.center_h.or(base.center_h),
            center_v: self.center_v.or(base.center_v),
            print_gridlines: self.print_gridlines.or(base.print_gridlines),
            print_headings: self.print_headings.or(base.print_headings),
        }
    }

    /// Paper size in millimetres with the orientation applied.
    pub fn paper_mm(&self) -> (f64, f64) {
        let p = self.paper.clone().unwrap_or_else(Paper::a4);
        if self.landscape.unwrap_or(false) {
            (p.height, p.width)
        } else {
            (p.width, p.height)
        }
    }

    /// Margins in millimetres (top, right, bottom, left), defaulting to Excel's "normal".
    pub fn margin_mm(&self) -> [f64; 4] {
        self.margin.unwrap_or([19.05, 17.78, 19.05, 17.78])
    }
}

/// The three sections of an Excel header/footer code.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeaderParts {
    pub left: String,
    pub center: String,
    pub right: String,
}

/// Splits `&Lleft&Ccentre&Rright`; text before any section marker is centred.
pub fn split_header(code: &str) -> HeaderParts {
    let mut parts = HeaderParts::default();
    let mut cur = 1usize;
    let mut chars = code.chars().peekable();
    let push = |cur: usize, s: &str, parts: &mut HeaderParts| match cur {
        0 => parts.left.push_str(s),
        1 => parts.center.push_str(s),
        _ => parts.right.push_str(s),
    };
    while let Some(c) = chars.next() {
        if c == '&' {
            match chars.peek().copied() {
                Some('L') => {
                    cur = 0;
                    chars.next();
                }
                Some('C') => {
                    cur = 1;
                    chars.next();
                }
                Some('R') => {
                    cur = 2;
                    chars.next();
                }
                Some('&') => {
                    chars.next();
                    push(cur, "&&", &mut parts);
                }
                _ => push(cur, "&", &mut parts),
            }
        } else {
            let mut buf = [0u8; 4];
            push(cur, c.encode_utf8(&mut buf), &mut parts);
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_write() {
        let mut p = PageSetup::default();
        assert!(p.set("page", "A4 landscape").unwrap());
        assert!(p.set("margin", "20mm 1.5cm").unwrap());
        assert!(p.set("scale", "fit-width").unwrap());
        assert!(p.set("header", "&L見積書&R&D").unwrap());
        assert!(p.set("center", "horizontal").unwrap());
        assert!(!p.set("cols", "A=10").unwrap());
        assert_eq!(p.paper_mm(), (297.0, 210.0));
        assert_eq!(p.margin, Some([20.0, 15.0, 20.0, 15.0]));
        let mut q = PageSetup::default();
        for (k, v) in p.pairs() {
            assert!(q.set(&k, &v).unwrap(), "{k}");
        }
        assert_eq!(p, q);
    }

    #[test]
    fn custom_paper_and_scale() {
        let mut p = PageSetup::default();
        p.set("page", "100x148mm").unwrap();
        assert_eq!(p.paper_mm(), (100.0, 148.0));
        p.set("scale", "85%").unwrap();
        assert_eq!(p.scale, Some(Scale::Percent(85.0)));
        p.set("scale", "fit 2x0").unwrap();
        assert_eq!(p.scale, Some(Scale::Fit { wide: 2, tall: 0 }));
        assert!(p.set("scale", "huge").is_err());
    }

    #[test]
    fn header_sections() {
        let h = split_header("&L左&C&P / &N&R&D");
        assert_eq!(
            (h.left.as_str(), h.center.as_str(), h.right.as_str()),
            ("左", "&P / &N", "&D")
        );
        assert_eq!(split_header("Title").center, "Title");
    }

    #[test]
    fn overlay() {
        let mut base = PageSetup::default();
        base.set("page", "A4 portrait").unwrap();
        base.set("margin", "10mm").unwrap();
        let mut sheet = PageSetup::default();
        sheet.set("page", "landscape").unwrap();
        let merged = sheet.over(&base);
        assert_eq!(merged.landscape, Some(true));
        assert_eq!(merged.paper.unwrap().name, "A4");
        assert_eq!(merged.margin, Some([10.0; 4]));
    }
}
