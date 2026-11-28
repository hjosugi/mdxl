//! SVG -> PNG, for Mermaid diagrams and SVG pictures: Excel only places
//! raster pictures.

use std::sync::{Arc, OnceLock};

use resvg::{tiny_skia, usvg};

/// Pixels rendered per CSS pixel, so pictures stay sharp when zoomed or printed.
pub const SCALE: f64 = 2.0;
/// Larger pictures are rendered at a lower density instead of failing.
const MAX_SIDE: f64 = 8_000.0;

/// System fonts, loaded once: scanning the font folders takes a moment.
fn fonts() -> Arc<usvg::fontdb::Database> {
    static DB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = usvg::fontdb::Database::new();
        db.load_system_fonts();
        // Generic families fall back to a face with Japanese glyphs when one
        // is installed, so labels do not come out as boxes.
        let has = |db: &usvg::fontdb::Database, name: &str| {
            db.faces()
                .any(|f| f.families.iter().any(|(n, _)| n == name))
        };
        for name in [
            "Noto Sans CJK JP",
            "Noto Sans JP",
            "Yu Gothic",
            "Meiryo",
            "Hiragino Sans",
            "IPAGothic",
        ] {
            if has(&db, name) {
                db.set_sans_serif_family(name);
                break;
            }
        }
        for name in [
            "Noto Serif CJK JP",
            "Noto Serif JP",
            "Yu Mincho",
            "IPAMincho",
        ] {
            if has(&db, name) {
                db.set_serif_family(name);
                break;
            }
        }
        Arc::new(db)
    })
    .clone()
}

/// The size an SVG asks for, in CSS pixels.
pub fn svg_size(svg: &str) -> Option<(f64, f64)> {
    let opt = usvg::Options {
        fontdb: fonts(),
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(svg, &opt).ok()?;
    let size = tree.size();
    Some((size.width() as f64, size.height() as f64))
}

/// Renders an SVG into a PNG that is `width` x `height` CSS pixels large
/// (at [`SCALE`] device pixels each). Returns the PNG bytes.
pub fn svg_to_png(svg: &str, width: f64, height: f64) -> Result<Vec<u8>, String> {
    let opt = usvg::Options {
        fontdb: fonts(),
        ..usvg::Options::default()
    };
    let tree = usvg::Tree::from_str(svg, &opt).map_err(|e| e.to_string())?;
    let size = tree.size();
    if !(width > 0.0 && height > 0.0 && size.width() > 0.0 && size.height() > 0.0) {
        return Err("the picture has no size".to_string());
    }
    let density = SCALE.min(MAX_SIDE / width.max(height));
    let (pw, ph) = (
        (width * density).round().max(1.0) as u32,
        (height * density).round().max(1.0) as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(pw, ph).ok_or("the picture is too large")?;
    let transform =
        tiny_skia::Transform::from_scale(pw as f32 / size.width(), ph as f32 / size.height());
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap.encode_png().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_at_twice_the_size() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#ff0000"/><text x="2" y="14" font-size="10">図</text></svg>"##;
        assert_eq!(svg_size(svg), Some((40.0, 20.0)));
        let png = svg_to_png(svg, 40.0, 20.0).unwrap();
        assert_eq!(mdxl_core::assets::image_size(&png), Some((80.0, 40.0)));
        let stretched = svg_to_png(svg, 100.0, 10.0).unwrap();
        assert_eq!(
            mdxl_core::assets::image_size(&stretched),
            Some((200.0, 20.0))
        );
        assert!(svg_to_png("<svg", 10.0, 10.0).is_err());
        assert!(svg_to_png(svg, 0.0, 10.0).is_err());
    }
}
