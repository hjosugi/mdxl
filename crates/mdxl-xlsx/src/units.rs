//! Unit conversions between OOXML and mdxl.
//!
//! mdxl measures everything in CSS pixels at 96 dpi. Excel stores row heights
//! in points, drawing coordinates in EMU and column widths in "characters":
//! multiples of the widest digit of the workbook's default font. That last
//! one is the reason grid-paper sheets drift between applications, so the
//! conversion here follows Excel's formula and is exactly invertible.

/// English Metric Units per CSS pixel (914400 per inch / 96).
pub const EMU_PER_PX: f64 = 9525.0;
/// EMU per point.
pub const EMU_PER_PT: f64 = 12700.0;

pub fn emu_to_px(emu: f64) -> f64 {
    emu / EMU_PER_PX
}

pub fn pt_to_px(pt: f64) -> f64 {
    pt * 96.0 / 72.0
}

pub fn px_to_pt(px: f64) -> f64 {
    px * 72.0 / 96.0
}

pub fn inch_to_mm(inch: f64) -> f64 {
    inch * 25.4
}

pub fn mm_to_inch(mm: f64) -> f64 {
    mm / 25.4
}

/// Rounds to two decimals, the precision mdxl's Markdown keeps.
pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// Font names compared without case, spaces or full-width forms, so that
/// `ＭＳ Ｐゴシック` and `MS PGothic` can be told apart from the same table.
fn font_key(name: &str) -> String {
    name.chars()
        .filter_map(|c| match c {
            ' ' | '\u{3000}' | '-' | '_' => None,
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0),
            _ => Some(c),
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// Width of a digit as a fraction of the em, per font family.
///
/// Excel measures the widest digit of the default font at the pixel size the
/// font is hinted for. Rounding `digit_em * ppem` reproduces the published
/// values for the fonts marked "verified"; the others are derived from the
/// fonts' advance widths and have not been checked against Excel.
const DIGIT_EM: &[(&[&str], f64)] = &[
    // Verified: Calibri 11 -> 7 (through the exception table below).
    (&["calibri", "carlito"], 0.507),
    // Verified: Aptos Narrow 11 -> 7 (Excel 2023 default, 64 px columns).
    (&["aptosnarrow"], 0.47),
    // Guess.
    (&["aptos", "aptosdisplay"], 0.56),
    // Verified: Arial 10 -> 7.
    (
        &[
            "arial",
            "liberationsans",
            "helvetica",
            "arimo",
            "notosanscjkjp",
            "notosansjp",
            "sourcehansans",
            "源ノ角ゴシック",
        ],
        0.556,
    ),
    // Verified: Yu Gothic 11 -> 8 (Japanese Excel 2016+, 72 px columns).
    (
        &[
            "yugothic",
            "游ゴシック",
            "yugothicui",
            "yugothicmedium",
            "游ゴシックmedium",
            "yugothiclight",
            "游ゴシックlight",
        ],
        0.555,
    ),
    // Verified: MS PGothic 11 -> 8 (Japanese Excel up to 2013, 72 px columns).
    // The MS bitmap strikes give half-width digits half an em.
    (
        &[
            "mspgothic",
            "mspゴシック",
            "msgothic",
            "msゴシック",
            "msuigothic",
            "msmincho",
            "ms明朝",
            "mspmincho",
            "msp明朝",
            "bizudgothic",
            "bizudゴシック",
            "bizudpgothic",
            "bizudpゴシック",
            "bizudmincho",
            "bizud明朝",
            "bizudpmincho",
            "bizudp明朝",
            "timesnewroman",
            "liberationserif",
        ],
        0.5,
    ),
    // Guess: half an em like the other Mincho faces.
    (&["yumincho", "游明朝", "yuminchodemibold"], 0.5),
    // Guess: Meiryo's Latin glyphs are close to Verdana's.
    (&["meiryo", "メイリオ"], 0.62),
    // Guess.
    (&["meiryoui"], 0.56),
    (&["verdana"], 0.636),
    (&["tahoma"], 0.546),
    (&["segoeui"], 0.539),
    (&["cambria", "century", "centurygothic"], 0.555),
    (
        &["couriernew", "liberationmono", "consolas", "notosansmono"],
        0.6,
    ),
];

/// Sizes where hinting makes the digit narrower or wider than rounding predicts.
const MDW_EXACT: &[(&str, f64, u32)] = &[("calibri", 11.0, 7), ("carlito", 11.0, 7)];

/// Maximum digit width in pixels of a font at a size in points: the unit of
/// Excel's column widths.
pub fn mdw(font: &str, size: f64) -> u32 {
    let key = font_key(font);
    if let Some(m) = MDW_EXACT
        .iter()
        .find(|(n, s, _)| *n == key && (*s - size).abs() < 0.01)
    {
        return m.2;
    }
    let em = DIGIT_EM
        .iter()
        .find(|(names, _)| names.contains(&key.as_str()))
        .map_or(0.55, |x| x.1);
    // GDI hints at whole pixels per em.
    let ppem = (pt_to_px(size.clamp(1.0, 409.0)) + 0.5).floor();
    ((em * ppem + 0.5).floor() as u32).max(1)
}

/// True for fonts that ship with Japanese Windows or Office. Used to pick
/// the locale-dependent built-in number formats.
pub fn is_japanese_font(font: &str) -> bool {
    let key = font_key(font);
    font.chars().any(|c| c as u32 >= 0x3040)
        || [
            "yugothic",
            "yumincho",
            "mspgothic",
            "msgothic",
            "msmincho",
            "mspmincho",
            "meiryo",
            "bizud",
            "msui",
        ]
        .iter()
        .any(|p| key.starts_with(p))
}

/// Column width in character units -> pixels (Excel's own formula).
pub fn width_to_px(width: f64, mdw: u32) -> f64 {
    if !width.is_finite() || width <= 0.0 {
        return 0.0;
    }
    let m = mdw.max(1) as f64;
    (((256.0 * width + (128.0 / m).trunc()) / 256.0) * m).trunc()
}

/// Pixels -> column width in character units; the exact inverse of
/// [`width_to_px`] for whole pixels.
pub fn px_to_width(px: u32, mdw: u32) -> f64 {
    let m = mdw.max(1);
    (px as u64 * 256 / m as u64) as f64 / 256.0
}

/// Padding Excel adds around the digits of a default-width column.
fn col_padding(mdw: u32) -> u32 {
    2 * mdw.div_ceil(4) + 1
}

/// Pixel width of a column that is `chars` digits wide by default. Excel
/// rounds the default width up to a multiple of eight pixels.
pub fn default_col_px(mdw: u32, chars: u32) -> u32 {
    (chars * mdw + col_padding(mdw)).div_ceil(8) * 8
}

/// The digit width whose default column is as wide as `col_px`, if any.
pub fn mdw_for_default_col(col_px: u32) -> Option<u32> {
    (1..=64).find(|m| default_col_px(*m, 8) == col_px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digit_widths_of_common_default_fonts() {
        assert_eq!(mdw("Calibri", 11.0), 7);
        assert_eq!(mdw("Arial", 10.0), 7);
        assert_eq!(mdw("Yu Gothic", 11.0), 8);
        assert_eq!(mdw("游ゴシック", 11.0), 8);
        assert_eq!(mdw("ＭＳ Ｐゴシック", 11.0), 8);
        assert_eq!(mdw("MS PGothic", 11.0), 8);
        assert_eq!(mdw("MS PGothic", 10.5), 7);
        assert_eq!(mdw("Aptos Narrow", 11.0), 7);
        // Unknown fonts scale with the size.
        assert!(mdw("Some Font", 20.0) > mdw("Some Font", 10.0));
        assert!(is_japanese_font("ＭＳ Ｐゴシック"));
        assert!(is_japanese_font("Yu Gothic"));
        assert!(!is_japanese_font("Calibri"));
    }

    #[test]
    fn excel_width_formula() {
        // Calibri 11: the default column is stored as 9.140625 and is 64 px.
        assert_eq!(width_to_px(9.140625, 7), 64.0);
        assert_eq!(width_to_px(8.43, 7), 59.0);
        assert_eq!(width_to_px(2.7109375, 7), 19.0);
        // MS PGothic 11: 9 characters are 72 px.
        assert_eq!(width_to_px(9.0, 8), 72.0);
        assert_eq!(width_to_px(0.0, 7), 0.0);
        assert_eq!(width_to_px(f64::NAN, 7), 0.0);
    }

    #[test]
    fn widths_survive_both_ways() {
        for m in 1..=40 {
            for px in 0..=2500 {
                assert_eq!(
                    width_to_px(px_to_width(px, m), m),
                    px as f64,
                    "mdw {m}, {px} px"
                );
            }
        }
    }

    #[test]
    fn default_column_widths() {
        // The pairs rust_xlsxwriter (and Excel) use.
        for (m, px) in [
            (6, 56),
            (7, 64),
            (8, 72),
            (9, 80),
            (11, 96),
            (12, 104),
            (13, 120),
        ] {
            assert_eq!(default_col_px(m, 8), px);
            assert_eq!(mdw_for_default_col(px), Some(m));
        }
    }

    #[test]
    fn lengths() {
        assert_eq!(emu_to_px(9525.0), 1.0);
        assert_eq!(emu_to_px(914_400.0), 96.0);
        assert_eq!(pt_to_px(13.5), 18.0);
        assert_eq!(px_to_pt(20.0), 15.0);
        assert!((inch_to_mm(0.7) - 17.78).abs() < 1e-9);
        assert!((mm_to_inch(25.4) - 1.0).abs() < 1e-12);
        assert_eq!(round2(17.066_666), 17.07);
    }
}
