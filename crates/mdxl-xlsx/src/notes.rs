//! What a conversion could not carry over, as short human-readable notes.

use std::collections::BTreeMap;

/// A kind of content mdxl (or Excel) has no place for. Counted per kind so a
/// workbook with ten thousand validated cells yields one line, not ten thousand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dropped {
    DataValidation,
    ConditionalFormatting,
    PatternFill,
    FormControls,
    Hyperlinks,
    Tables,
    AutoFilter,
    Protection,
    Sparklines,
    ArrayFormulas,
    DataTables,
    ScopedNames,
    PictureEffects,
    UnsupportedShapes,
    UnsupportedCharts,
    HeaderFooterVariants,
    Outline,
}

impl Dropped {
    fn text(self) -> &'static str {
        match self {
            Dropped::DataValidation => "unsupported data validation rules were skipped",
            Dropped::ConditionalFormatting => {
                "unsupported conditional formatting rules were skipped"
            }
            Dropped::PatternFill => {
                "unsupported gradient fills were replaced by the nearest solid colour"
            }
            Dropped::FormControls => {
                "form controls and embedded objects (buttons, check boxes, OLE) are not carried over"
            }
            Dropped::Hyperlinks => "hyperlinks on cells are not carried over (the text is kept)",
            Dropped::Tables => "table definitions (structured ranges) are not carried over",
            Dropped::AutoFilter => "auto-filters are not carried over",
            Dropped::Protection => "sheet protection is not carried over",
            Dropped::Sparklines => "sparklines are not carried over",
            Dropped::ArrayFormulas => {
                "array formulas were converted to ordinary (dynamic array) formulas"
            }
            Dropped::DataTables => "what-if data tables were replaced by their values",
            Dropped::ScopedNames => "sheet-scoped names became workbook-scoped",
            Dropped::PictureEffects => {
                "cropping, rotation and effects on pictures are not carried over"
            }
            Dropped::UnsupportedShapes => "shapes that could not be drawn were skipped",
            Dropped::UnsupportedCharts => "charts of an unsupported type were skipped",
            Dropped::HeaderFooterVariants => {
                "separate first-page and even-page headers/footers are not carried over"
            }
            Dropped::Outline => "row and column grouping (outlines) is not carried over",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Notes {
    free: Vec<String>,
    counted: BTreeMap<Dropped, (usize, Vec<String>)>,
}

impl Notes {
    /// A one-off note. Repeats are dropped.
    pub fn add(&mut self, note: impl Into<String>) {
        let note = note.into();
        if !self.free.contains(&note) {
            self.free.push(note);
        }
    }

    /// Records `n` occurrences of a kind of loss at `place` (a sheet name).
    pub fn count(&mut self, kind: Dropped, place: &str, n: usize) {
        if n == 0 {
            return;
        }
        let e = self.counted.entry(kind).or_default();
        e.0 += n;
        if !place.is_empty() && !e.1.iter().any(|p| p == place) {
            e.1.push(place.to_string());
        }
    }

    pub fn finish(self) -> Vec<String> {
        let mut out: Vec<String> = self
            .counted
            .into_iter()
            .map(|(kind, (n, places))| {
                let mut line = format!("{} ({n}", kind.text());
                if !places.is_empty() {
                    let shown: Vec<&str> = places.iter().take(5).map(String::as_str).collect();
                    line.push_str(&format!("; {}", shown.join(", ")));
                    if places.len() > shown.len() {
                        line.push_str(", ...");
                    }
                }
                line.push(')');
                line
            })
            .collect();
        out.extend(self.free);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_grouped() {
        let mut n = Notes::default();
        n.count(Dropped::Tables, "A", 2);
        n.count(Dropped::Tables, "B", 1);
        n.count(Dropped::Tables, "A", 1);
        n.count(Dropped::Tables, "A", 0);
        n.add("once");
        n.add("once");
        let out = n.finish();
        assert_eq!(
            out,
            vec![
                "table definitions (structured ranges) are not carried over (4; A, B)".to_string(),
                "once".to_string()
            ]
        );
    }
}
