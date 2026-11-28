//! Portable representations of common DrawingML shapes.
use crate::{
    color::{self, Theme},
    xml::{self, Node},
};
pub fn svg(node: Node, size: (f64, f64), theme: &Theme) -> Option<String> {
    let (w, h) = size;
    let prop = xml::child(node, "spPr")?;
    let geom = xml::child(prop, "prstGeom")
        .and_then(|n| n.attribute("prst"))
        .unwrap_or("rect");
    let paint = |p: Node, default: &str| {
        if xml::child(p, "noFill").is_some() {
            return "none".to_owned();
        }
        xml::child(p, "solidFill")
            .and_then(|f| xml::elements(f).find_map(|c| theme.drawing_color(c)))
            .map(|(c, _)| color::to_hex(c))
            .unwrap_or_else(|| default.to_owned())
    };
    let fill = paint(prop, "none");
    let stroke = xml::child(prop, "ln")
        .map(|n| paint(n, "#000000"))
        .unwrap_or_else(|| "#000000".into());
    let shape = match geom {
        "ellipse" => format!(
            "<ellipse cx='{}' cy='{}' rx='{}' ry='{}'/>",
            w / 2.,
            h / 2.,
            w / 2.,
            h / 2.
        ),
        "line" | "straightConnector1" => format!("<path d='M0 0 L{w} {h}'/>"),
        "triangle" => format!("<polygon points='{},0 {w},{h} 0,{h}'/>", w / 2.),
        "diamond" => format!(
            "<polygon points='{},0 {w},{} {},{h} 0,{}'/>",
            w / 2.,
            h / 2.,
            w / 2.,
            h / 2.
        ),
        "roundRect" | "rect" => format!(
            "<rect width='{w}' height='{h}' rx='{}'/>",
            if geom == "roundRect" { 6 } else { 0 }
        ),
        _ => return None,
    };
    let label: String = node
        .descendants()
        .filter(|c| c.has_tag_name("t"))
        .map(xml::text)
        .collect();
    Some(format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}'><g fill='{fill}' stroke='{stroke}'>{shape}</g><text x='50%' y='50%' dominant-baseline='central' text-anchor='middle'>{}</text></svg>",
        mdxl_core::html::escape(&label)
    ))
}
