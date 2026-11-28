//! Building a workbook from plain data.
//!
//! Importers (xlsx, PDF) describe what they found as a [`BookSpec`]; turning
//! that into a [`Book`] and saving it yields canonical mdxl Markdown.

use std::collections::BTreeMap;
use std::sync::Arc;

use ironcalc_base::types as ic;

use crate::book::{Book, new_model};
use crate::cell::{Decoded, Input, Sugar};
use crate::doc::{Block, Doc, Object, ObjectKind, Part, SheetMeta};
use crate::load::{Settings, TableData, apply_table, sanitize_sheet_name};
use crate::page::PageSetup;
use crate::refs::{MAX_COL, MAX_ROW, Rect};
use crate::scan::plain_text;
use crate::style::{CellStyle, DEFAULT_FONT, DEFAULT_SIZE, diff};

#[derive(Clone, Debug)]
pub struct CellSpec {
    pub row: i32,
    pub col: i32,
    pub input: Input,
    /// The complete style; `None` means the workbook default.
    pub style: Option<CellStyle>,
}

#[derive(Clone, Debug)]
pub struct ObjectSpec {
    pub kind: ObjectKind,
    pub at: Option<(i32, i32)>,
    pub offset: (f64, f64),
    pub size: Option<(f64, f64)>,
}

#[derive(Clone, Debug, Default)]
pub struct SheetSpec {
    pub features: crate::features::Features,
    pub name: String,
    pub cells: Vec<CellSpec>,
    /// Styles for whole columns `(first, last, style)` and rows `(row, style)`.
    pub col_styles: Vec<(i32, i32, CellStyle)>,
    pub row_styles: Vec<(i32, CellStyle)>,
    /// Widths and heights in CSS pixels: `(first, last, px)`.
    pub col_widths: Vec<(i32, i32, f64)>,
    pub row_heights: Vec<(i32, i32, f64)>,
    pub hidden_cols: Vec<(i32, i32)>,
    pub hidden_rows: Vec<(i32, i32)>,
    pub merges: Vec<Rect>,
    pub frozen_rows: i32,
    pub frozen_cols: i32,
    pub hide_gridlines: bool,
    pub hidden: bool,
    pub tab_color: Option<String>,
    pub default_col: Option<f64>,
    pub default_row: Option<f64>,
    pub page: PageSetup,
    pub print_area: Option<Rect>,
    pub repeat_rows: Option<(i32, i32)>,
    pub repeat_cols: Option<(i32, i32)>,
    pub page_break_preview: bool,
    pub row_breaks: Vec<i32>,
    pub col_breaks: Vec<i32>,
    pub objects: Vec<ObjectSpec>,
    /// Markdown placed between the sheet's heading and its table.
    pub intro: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct BookSpec {
    pub title: Option<String>,
    pub font: Option<String>,
    pub font_size: Option<f64>,
    pub default_col: Option<f64>,
    pub default_row: Option<f64>,
    pub page: PageSetup,
    pub sheets: Vec<SheetSpec>,
    /// Defined names: `(name, reference or formula)`.
    pub names: Vec<(String, String)>,
    pub assets: BTreeMap<String, Vec<u8>>,
    /// Start every sheet after the first on a new page.
    pub page_breaks: bool,
}

impl Book {
    /// Builds a workbook from a specification.
    pub fn from_spec(spec: BookSpec) -> Result<Book, String> {
        let mut warnings = Vec::new();
        let mut doc = Doc {
            title: spec.title.clone(),
            had_front_matter: spec.title.is_some(),
            page: spec.page.clone(),
            font: spec
                .font
                .clone()
                .unwrap_or_else(|| DEFAULT_FONT.to_string()),
            font_size: spec.font_size.unwrap_or(DEFAULT_SIZE),
            parts: vec![Part {
                name: "1.md".into(),
                blocks: Vec::new(),
            }],
            ..Doc::default()
        };
        if let Some(v) = spec.default_col {
            doc.default_col = v;
        }
        if let Some(v) = spec.default_row {
            doc.default_row = v;
        }

        let mut model = new_model()?;

        // Names first, so formulas can refer to any sheet.
        let mut names: Vec<String> = Vec::new();
        for (i, sheet) in spec.sheets.iter().enumerate() {
            let wanted = sanitize_sheet_name(&sheet.name);
            let wanted = if wanted.is_empty() {
                format!("Sheet{}", i + 1)
            } else {
                wanted
            };
            let mut name = wanted.clone();
            let mut n = 2;
            while names
                .iter()
                .any(|x| x.to_lowercase() == name.to_lowercase())
            {
                let suffix = format!(" ({n})");
                let keep: String = wanted.chars().take(31 - suffix.chars().count()).collect();
                name = format!("{keep}{suffix}");
                n += 1;
            }
            if i == 0 {
                if model.workbook.worksheets[0].name != name {
                    model.rename_sheet_by_index(0, &name)?;
                }
            } else {
                model.add_sheet(&name)?;
            }
            names.push(name);
        }

        let base = CellStyle {
            font: doc.font.clone(),
            size: doc.font_size,
            ..CellStyle::default()
        };
        let mut next_id = 0u64;
        for (i, sheet) in spec.sheets.iter().enumerate() {
            let sheet_id = model.workbook.worksheets[i].sheet_id;
            let name = names[i].clone();
            let blocks = &mut doc.parts[0].blocks;
            if i > 0 && spec.page_breaks {
                blocks.push(Block::PageBreak);
            }
            blocks.push(Block::Heading {
                level: 1,
                text: name.clone(),
            });
            if let Some(intro) = sheet.intro.as_ref().filter(|t| !t.trim().is_empty()) {
                blocks.push(Block::Text(intro.trim().to_string()));
            }
            blocks.push(Block::Table { sheet_id });
            for o in &sheet.objects {
                next_id += 1;
                blocks.push(Block::Object(Object {
                    id: next_id,
                    kind: o.kind.clone(),
                    at: o.at,
                    offset: o.offset,
                    size: o.size,
                    unknown: Vec::new(),
                }));
            }

            let mut meta = SheetMeta {
                // A heading only names the sheet if it reads back identically.
                features: sheet.features.clone(),
                explicit_name: sanitize_sheet_name(&plain_text(&name)) != name,
                default_col: sheet.default_col,
                default_row: sheet.default_row,
                page: sheet.page.clone(),
                print_area: sheet.print_area,
                repeat_rows: sheet.repeat_rows,
                repeat_cols: sheet.repeat_cols,
                page_break_preview: sheet.page_break_preview,
                row_breaks: sheet.row_breaks.clone(),
                col_breaks: sheet.col_breaks.clone(),
                ..SheetMeta::default()
            };

            let mut data = TableData {
                settings: Settings {
                    col_px: sheet.col_widths.clone(),
                    row_px: sheet.row_heights.clone(),
                    hide_cols: sheet.hidden_cols.clone(),
                    hide_rows: sheet.hidden_rows.clone(),
                    merges: sheet.merges.clone(),
                    freeze: (sheet.frozen_rows, sheet.frozen_cols),
                    gridlines: !sheet.hide_gridlines,
                    state: sheet.hidden.then_some(ic::SheetState::Hidden),
                    tab: sheet.tab_color.clone(),
                },
                ..TableData::default()
            };
            for (a, b, style) in &sheet.col_styles {
                let decls = diff(&base, style);
                if !decls.is_empty() {
                    data.rules
                        .push((vec![Rect::new(1, *a, MAX_ROW, *b)], decls));
                }
            }
            for (r, style) in &sheet.row_styles {
                let decls = diff(&base, style);
                if !decls.is_empty() {
                    data.rules
                        .push((vec![Rect::new(*r, 1, *r, MAX_COL)], decls));
                }
            }
            for cell in &sheet.cells {
                let style = cell.style.clone().unwrap_or_else(|| base.clone());
                data.cells.push((
                    cell.row,
                    cell.col,
                    Decoded {
                        input: cell.input.clone(),
                        implied_format: None,
                        quote_prefix: style.quote_prefix,
                        sugar: Sugar::default(),
                    },
                ));
                data.styles.push((cell.row, cell.col, style));
            }
            let mut warn = |m: String| warnings.push(format!("{name}: {m}"));
            apply_table(&mut model, &mut meta, i as u32, &data, &base, &mut warn);
            doc.sheets.insert(sheet_id, Arc::new(meta));
        }

        for (name, formula) in &spec.names {
            let formula = formula.trim().trim_start_matches('=');
            if let Err(e) = model.new_defined_name(name, None, formula) {
                warnings.push(format!("name '{name}': {e}"));
            }
        }

        model.evaluate();
        let mut book = Book::assemble(model, doc, warnings, next_id);
        book.assets = spec.assets;
        Ok(book)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book::Value;
    use crate::style::{Edge, Line};

    #[test]
    fn spec_to_markdown_and_back() {
        let base = CellStyle::default();
        let header = CellStyle {
            bold: true,
            fill: Some("#DDEBF7".into()),
            bottom: Some(Edge::new(Line::Hair, "#000000")),
            ..base.clone()
        };
        let money = CellStyle {
            format: "#,##0".into(),
            ..base.clone()
        };
        let cell = |row, col, input, style: &CellStyle| CellSpec {
            row,
            col,
            input,
            style: Some(style.clone()),
        };
        let spec = BookSpec {
            title: Some("Import".into()),
            page_breaks: true,
            sheets: vec![
                SheetSpec {
                    name: "売上".into(),
                    cells: vec![
                        cell(1, 1, Input::Text("品目".into()), &header),
                        cell(1, 2, Input::Text("金額".into()), &header),
                        cell(2, 1, Input::Text("りんご".into()), &base),
                        cell(2, 2, Input::Number(1200.0), &money),
                        cell(3, 2, Input::Formula("=SUM(B2:B2)*集計!A1".into()), &money),
                    ],
                    col_widths: vec![(1, 1, 120.0)],
                    col_styles: vec![(
                        3,
                        3,
                        CellStyle {
                            fill: Some("#EEEEEE".into()),
                            ..base.clone()
                        },
                    )],
                    merges: vec![Rect::new(5, 1, 5, 2)],
                    frozen_rows: 1,
                    objects: vec![ObjectSpec {
                        kind: ObjectKind::Image {
                            alt: "図".into(),
                            src: "image/a.png".into(),
                            title: None,
                        },
                        at: Some((2, 4)),
                        offset: (0.0, 0.0),
                        size: Some((100.0, 50.0)),
                    }],
                    ..SheetSpec::default()
                },
                SheetSpec {
                    name: "集計".into(),
                    cells: vec![CellSpec {
                        row: 1,
                        col: 1,
                        input: Input::Number(2.0),
                        style: None,
                    }],
                    ..SheetSpec::default()
                },
            ],
            ..BookSpec::default()
        };
        let book = Book::from_spec(spec).unwrap();
        assert!(book.warnings.is_empty(), "{:?}", book.warnings);
        assert_eq!(book.value(0, 3, 2), Value::Number(2400.0));
        assert_eq!(book.style(0, 1, 1).bottom.unwrap().line, Line::Hair);
        // A styled column does not leak into cells that carry their own style.
        assert_eq!(book.style(0, 9, 3).fill.as_deref(), Some("#EEEEEE"));

        let md = book.to_markdown();
        assert!(md.contains("# 売上"), "{md}");
        assert!(md.contains("+++"), "{md}");
        assert!(md.contains("<!-- mdxl at: D2; size: 100x50 -->"), "{md}");
        let again = Book::from_markdown(&md).unwrap();
        assert_eq!(again.sheet_names(), vec!["売上", "集計"]);
        assert_eq!(again.value(0, 3, 2), Value::Number(2400.0));
        assert_eq!(again.to_markdown(), md);
        assert_eq!(again.merges(0), vec![Rect::new(5, 1, 5, 2)]);
        assert_eq!(again.frozen(0), (1, 0));
    }
}
