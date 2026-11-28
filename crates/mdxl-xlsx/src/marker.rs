//! The note mdxl leaves in a picture's alt text.
//!
//! Excel only holds raster pictures, so a Mermaid diagram or an SVG is
//! exported as a PNG. To get the source back on import it travels in the
//! picture's description, after whatever alt text the picture had:
//!
//! ```text
//! alt text
//! mdxl:mermaid natural=480x320
//! pie title ...
//! ```
//!
//! The marker line also records two things Excel cannot express: that the
//! object had no anchor (`flow=`, with the cell it was parked at) and that it
//! had no explicit size (`natural=`, with the size it was drawn at). They only
//! count while the picture is still where and how the export left it.

use mdxl_core::refs::{cell_name, parse_cell};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The payload is Mermaid source.
    Mermaid,
    /// The payload is the SVG the picture was rendered from.
    Svg,
    /// An ordinary picture; the marker only carries placement notes.
    Image,
}

impl Kind {
    fn tag(self) -> &'static str {
        match self {
            Kind::Mermaid => crate::MERMAID_MARKER,
            Kind::Svg => crate::SVG_MARKER,
            Kind::Image => "mdxl:image",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub kind: Kind,
    /// Where an unanchored object was put: `(row, col, x, y)`.
    pub flow: Option<(i32, i32, i32, i32)>,
    /// The size an object without one was drawn at.
    pub natural: Option<(f64, f64)>,
    /// Asset path of the SVG.
    pub name: Option<String>,
}

impl Marker {
    pub fn new(kind: Kind) -> Marker {
        Marker {
            kind,
            flow: None,
            natural: None,
            name: None,
        }
    }

    /// True when the marker says nothing beyond its kind.
    pub fn is_bare(&self) -> bool {
        self.flow.is_none() && self.natural.is_none() && self.name.is_none()
    }

    fn line(&self) -> String {
        let mut out = self.kind.tag().to_string();
        if let Some((r, c, x, y)) = self.flow {
            out.push_str(&format!(" flow={}+{x},{y}", cell_name(r, c)));
        }
        if let Some((w, h)) = self.natural {
            out.push_str(&format!(" natural={w}x{h}"));
        }
        // Last, because a file name may contain spaces.
        if let Some(n) = &self.name {
            out.push_str(&format!(" name={n}"));
        }
        out
    }

    fn parse_line(line: &str) -> Option<Marker> {
        let kind = [Kind::Mermaid, Kind::Svg, Kind::Image]
            .into_iter()
            .find(|k| {
                line.strip_prefix(k.tag())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            })?;
        let mut m = Marker::new(kind);
        let mut rest = line[kind.tag().len()..].trim_start();
        while !rest.is_empty() {
            if let Some(name) = rest.strip_prefix("name=") {
                m.name = Some(name.to_string());
                break;
            }
            let (item, tail) = rest.split_once(' ').unwrap_or((rest, ""));
            rest = tail.trim_start();
            if let Some(v) = item.strip_prefix("flow=") {
                m.flow = v.split_once('+').and_then(|(cell, off)| {
                    let (r, c) = parse_cell(cell)?;
                    let (x, y) = off.split_once(',')?;
                    Some((r, c, x.parse().ok()?, y.parse().ok()?))
                });
            } else if let Some(v) = item.strip_prefix("natural=") {
                m.natural = v
                    .split_once('x')
                    .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
            }
        }
        Some(m)
    }
}

/// Builds a picture description: the alt text, then the marker and payload.
pub fn write(alt: &str, marker: &Marker, payload: &str) -> String {
    let mut out = String::new();
    if !alt.is_empty() {
        out.push_str(alt);
        out.push('\n');
    }
    out.push_str(&marker.line());
    if !payload.is_empty() {
        out.push('\n');
        out.push_str(payload);
    }
    out
}

/// Splits a picture description into the alt text and, if mdxl left one, the
/// marker with its payload.
pub fn parse(descr: &str) -> (String, Option<(Marker, String)>) {
    let descr = descr.replace("\r\n", "\n").replace('\r', "\n");
    let mut offset = 0;
    for line in descr.split('\n') {
        if let Some(m) = Marker::parse_line(line) {
            let alt = descr[..offset].trim_end_matches('\n').to_string();
            let payload = descr
                .get(offset + line.len() + 1..)
                .unwrap_or("")
                .to_string();
            return (alt, Some((m, payload)));
        }
        offset += line.len() + 1;
    }
    (descr, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_round_trip() {
        let mut m = Marker::new(Kind::Mermaid);
        let text = write("", &m, "pie title x\n  \"a\" : 1");
        assert_eq!(text, "mdxl:mermaid\npie title x\n  \"a\" : 1");
        assert_eq!(
            parse(&text),
            (
                String::new(),
                Some((m.clone(), "pie title x\n  \"a\" : 1".into()))
            )
        );

        m.flow = Some((20, 1, 8, 0));
        m.natural = Some((480.0, 320.5));
        let text = write("", &m, "graph TD");
        assert_eq!(
            text,
            "mdxl:mermaid flow=A20+8,0 natural=480x320.5\ngraph TD"
        );
        assert_eq!(parse(&text).1.unwrap().0, m);

        let svg = Marker {
            kind: Kind::Svg,
            flow: None,
            natural: None,
            name: Some("image/my shape 1.svg".into()),
        };
        let text = write("注記\n2 行目", &svg, "<svg/>");
        let (alt, found) = parse(&text);
        assert_eq!(alt, "注記\n2 行目");
        assert_eq!(found, Some((svg, "<svg/>".into())));

        let image = Marker {
            flow: Some((3, 2, 0, 0)),
            ..Marker::new(Kind::Image)
        };
        let text = write("ロゴ", &image, "");
        assert_eq!(text, "ロゴ\nmdxl:image flow=B3+0,0");
        assert_eq!(parse(&text), ("ロゴ".into(), Some((image, String::new()))));
    }

    #[test]
    fn ordinary_alt_text_is_left_alone() {
        assert_eq!(parse("a logo"), ("a logo".into(), None));
        assert_eq!(parse("mdxl:mermaidx"), ("mdxl:mermaidx".into(), None));
        assert_eq!(parse(""), (String::new(), None));
        // Garbage after a marker does not break it.
        let (_, m) = parse("mdxl:image flow=?? natural=axb");
        assert_eq!(m.unwrap().0, Marker::new(Kind::Image));
    }
}
