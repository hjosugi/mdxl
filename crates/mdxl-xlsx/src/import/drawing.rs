//! Drawings use cell anchors with offsets in EMUs.
use super::sheet::Geometry;
use crate::{
    color::Theme,
    marker::{self, Kind},
    notes::{Dropped, Notes},
    pkg::{MAX_MEDIA, Package},
    units::emu_to_px,
    xml::{self, Node},
};
use mdxl_core::{
    ObjectKind,
    refs::{MAX_COL, MAX_ROW},
    spec::ObjectSpec,
};
use std::collections::BTreeMap;

pub struct Env<'a> {
    pub sheet: usize,
    pub sheet_names: &'a [String],
    pub geometry: &'a Geometry,
    pub theme: &'a Theme,
}
fn position(n: Node) -> Option<(i32, i32, f64, f64)> {
    let cell = |key, limit| {
        xml::child(n, key)?
            .text()?
            .parse::<i32>()
            .ok()
            .filter(|v| (0..limit).contains(v))
            .map(|v| v + 1)
    };
    let off = |key| {
        emu_to_px(
            xml::child(n, key)
                .and_then(|v| v.text()?.parse().ok())
                .unwrap_or_default(),
        )
    };
    Some((
        cell("row", MAX_ROW)?,
        cell("col", MAX_COL)?,
        off("colOff"),
        off("rowOff"),
    ))
}
pub fn import(
    pkg: &mut Package,
    part: &str,
    env: &Env,
    assets: &mut BTreeMap<String, Vec<u8>>,
    notes: &mut Notes,
) -> Vec<ObjectSpec> {
    let mut objects = vec![];
    let name = &env.sheet_names[env.sheet];
    let doc = match pkg.read_text(part) {
        Ok(Some(v)) => v,
        _ => {
            notes.add(format!("{name}: missing drawing"));
            return objects;
        }
    };
    let Ok(doc) = xml::parse(&doc) else {
        notes.add(format!("{name}: invalid drawing"));
        return objects;
    };
    let rels = pkg.rels(part);
    let target = |n: Node, key| {
        xml::attr_any(n, key)
            .and_then(|id| rels.get(id))
            .filter(|r| !r.external)
    };
    let g = env.geometry;
    for a in xml::elements(doc.root_element()) {
        let (r, c, x, y) = if let Some(from) = xml::child(a, "from").and_then(position) {
            from
        } else if let Some(p) = xml::child(a, "pos") {
            let (c, x) = g.cols.locate(
                emu_to_px(xml::attr_f64(p, "x").unwrap_or_default()),
                MAX_COL,
            );
            let (r, y) = g.rows.locate(
                emu_to_px(xml::attr_f64(p, "y").unwrap_or_default()),
                MAX_ROW,
            );
            (r, c, x, y)
        } else {
            continue;
        };
        let mut size = xml::child(a, "ext")
            .and_then(|n| {
                Some((
                    emu_to_px(xml::attr_f64(n, "cx")?),
                    emu_to_px(xml::attr_f64(n, "cy")?),
                ))
            })
            .or_else(|| {
                let (r2, c2, x2, y2) = position(xml::child(a, "to")?)?;
                Some((
                    g.cols.offset(c2) + x2 - g.cols.offset(c) - x,
                    g.rows.offset(r2) + y2 - g.rows.offset(r) - y,
                ))
            })
            .filter(|(w, h)| w.is_finite() && h.is_finite() && *w > 0. && *h > 0.);
        let mut anchor = Some((r, c));
        let mut offset = (x, y);
        let prop = xml::descendant(a, "cNvPr");
        let descr = prop.and_then(|p| p.attribute("descr")).unwrap_or("");
        let (alt, mark) = marker::parse(descr);
        if let Some((m, _)) = &mark {
            if let Some((mr, mc, mx, my)) = m.flow
                && (r, c) == (mr, mc)
                && (x - mx as f64).abs() < 1.1
                && (y - my as f64).abs() < 1.1
            {
                anchor = None;
                offset = (0., 0.);
            }
            if let (Some((w, h)), Some((mw, mh))) = (size, m.natural)
                && (w - mw).abs() < 1.1
                && (h - mh).abs() < 1.1
            {
                size = None;
            }
        }
        let mut picture = |filename: &str, bytes: Vec<u8>| {
            let src = mdxl_core::assets::unique_image_path(&|p| assets.contains_key(p), filename);
            assets.insert(src.clone(), bytes);
            ObjectKind::Image {
                src,
                alt: alt.clone(),
                title: None,
            }
        };
        let kind = if let Some((m, code)) = &mark
            && m.kind == Kind::Mermaid
        {
            ObjectKind::Mermaid { code: code.clone() }
        } else if let Some((m, svg)) = &mark
            && m.kind == Kind::Svg
        {
            picture(
                m.name.as_deref().unwrap_or("shape.svg"),
                svg.as_bytes().to_vec(),
            )
        } else if let Some(blip) = xml::descendant(a, "blip") {
            let Some(rel) = target(blip, "embed") else {
                notes.add(format!("{name}: external or missing picture"));
                continue;
            };
            let Ok(Some(bytes)) = pkg.read(&rel.target, MAX_MEDIA) else {
                notes.add(format!("{name}: missing picture data"));
                continue;
            };
            if a.descendants().any(|node| {
                node.has_tag_name("srcRect") && node.attributes().any(|v| v.value() != "0")
                    || node.has_tag_name("xfrm") && node.attribute("rot").is_some_and(|v| v != "0")
                    || node.has_tag_name("effectLst") && node.children().any(|c| c.is_element())
            }) {
                notes.count(Dropped::PictureEffects, name, 1);
            }
            picture(&rel.target, bytes)
        } else if let Some(chart) = xml::descendant(a, "chart") {
            let code = target(chart, "id")
                .and_then(|rel| pkg.read_text(&rel.target).ok().flatten())
                .and_then(|t| super::chart::mermaid(&t, name));
            let Some(code) = code else {
                notes.count(Dropped::UnsupportedCharts, name, 1);
                continue;
            };
            ObjectKind::Mermaid { code }
        } else if let Some(shape) = xml::child(a, "sp").or_else(|| xml::child(a, "cxnSp")) {
            let Some(svg) = super::shape::svg(shape, size.unwrap_or((160., 80.)), env.theme) else {
                notes.count(Dropped::UnsupportedShapes, name, 1);
                continue;
            };
            picture("shape.svg", svg.into_bytes())
        } else {
            notes.count(Dropped::UnsupportedShapes, name, 1);
            continue;
        };
        objects.push(ObjectSpec {
            kind,
            at: anchor,
            offset,
            size,
        });
    }
    objects
}
