//! Range rules and cell annotations stored alongside the worksheet grid.
use std::collections::BTreeMap;

use crate::props::{Item, Props};
use crate::refs::{cell_name, parse_cell, parse_range, split_sheet_ref};
use crate::{Book, CellStyle, Decl, Rect, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub range: Rect,
    pub op: String,
    pub value: f64,
    pub style: Vec<Decl>,
}
impl Condition {
    pub fn parse(selector: &str, style: Vec<Decl>) -> Option<Self> {
        let fields: Vec<_> = selector.split_whitespace().collect();
        let [range, op, value] = fields.as_slice() else {
            return None;
        };
        if !matches!(*op, ">" | ">=" | "<" | "<=" | "=" | "<>" | "!=") {
            return None;
        }
        let value = value.parse::<f64>().ok().filter(|v| v.is_finite())?;
        Some(Self {
            range: parse_range(range)?,
            op: (*op).to_string(),
            value,
            style,
        })
    }
    fn matches(&self, v: f64) -> bool {
        match self.op.as_str() {
            ">" => v > self.value,
            ">=" => v >= self.value,
            "<" => v < self.value,
            "<=" => v <= self.value,
            "=" => v == self.value,
            "<>" | "!=" => v != self.value,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ListSource {
    Values(Vec<String>),
    Reference(String),
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    #[serde(default)]
    pub author: String,
    pub text: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default)]
    pub bold: bool,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub script: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Ruby {
    pub start: usize,
    pub end: usize,
    pub text: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rich {
    /// Excel stores readings even when the sheet hides them.
    #[serde(default)]
    pub hide_ruby: bool,
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(default)]
    pub ruby: Vec<Ruby>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pattern {
    pub kind: String,
    pub fg: String,
    pub bg: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Features {
    pub conditions: Vec<Condition>,
    pub lists: Vec<(Rect, ListSource)>,
    pub notes: BTreeMap<(i32, i32), Note>,
    pub rich: BTreeMap<(i32, i32), Rich>,
    pub patterns: BTreeMap<(i32, i32), Pattern>,
}

impl Features {
    pub(crate) fn load(&mut self, key: &str, value: &str) -> Result<(), String> {
        let (addr, json) = value
            .split_once(char::is_whitespace)
            .ok_or("expected an address and value")?;
        if key == "list" {
            let range = parse_range(addr).ok_or("invalid list range")?;
            self.lists.push((
                range,
                serde_json::from_str(json.trim()).map_err(|e| e.to_string())?,
            ));
        } else {
            let address = parse_cell(addr).ok_or("invalid cell address")?;
            match key {
                "note" => {
                    self.notes.insert(
                        address,
                        serde_json::from_str(json.trim()).map_err(|e| e.to_string())?,
                    );
                }
                "rich" => {
                    self.rich.insert(
                        address,
                        serde_json::from_str(json.trim()).map_err(|e| e.to_string())?,
                    );
                }
                "pattern" => {
                    let p: Pattern =
                        serde_json::from_str(json.trim()).map_err(|e| e.to_string())?;
                    self.patterns.insert(address, p);
                }
                _ => return Err("unknown cell property".into()),
            }
        }
        Ok(())
    }
    pub(crate) fn save(&self, props: &mut Props) {
        fn cell_props<T: Serialize>(map: &BTreeMap<(i32, i32), T>, props: &mut Props, key: &str) {
            for (&(r, c), v) in map {
                props.push(
                    key,
                    format!("{} {}", cell_name(r, c), serde_json::to_string(v).unwrap()),
                );
            }
        }
        for rule in &self.conditions {
            props.items.push(Item::Condition(rule.clone()));
        }
        for (r, src) in &self.lists {
            props.push(
                "list",
                format!("{r} {}", serde_json::to_string(src).unwrap()),
            );
        }
        cell_props(&self.notes, props, "note");
        cell_props(&self.rich, props, "rich");
        cell_props(&self.patterns, props, "pattern");
    }
}

impl Book {
    pub fn display_style(&self, si: u32, r: i32, c: i32) -> CellStyle {
        let mut s = self.style(si, r, c);
        if let Some(meta) = self.meta(si)
            && !meta.features.conditions.is_empty()
            && let Value::Number(v) = self.value(si, r, c)
        {
            for rule in meta
                .features
                .conditions
                .iter()
                .rev()
                .filter(|rule| rule.range.contains(r, c) && rule.matches(v))
            {
                for d in &rule.style {
                    d.apply(&mut s);
                }
            }
        }
        s
    }
    pub fn list_options(&self, si: u32, r: i32, c: i32) -> Option<Vec<String>> {
        let (_, source) = self
            .meta(si)?
            .features
            .lists
            .iter()
            .find(|(area, _)| area.contains(r, c))?;
        match source {
            ListSource::Values(v) => Some(v.clone()),
            ListSource::Reference(src) => {
                let (sheet, addr) = split_sheet_ref(src.trim_start_matches('='));
                let sheet = match sheet {
                    Some(s) => self.sheet_index_by_name(&s)?,
                    None => si,
                };
                let rect = parse_range(addr)?;
                let ws = self.ws(sheet)?;
                let mut cells: BTreeMap<_, _> = BTreeMap::new();
                for (r, c, _) in ws.sheet_data.cells() {
                    if rect.contains(r, c) {
                        let s = self.display(sheet, r, c);
                        if !s.is_empty() {
                            cells.insert((r, c), s);
                        }
                    }
                }
                Some(cells.into_values().collect())
            }
        }
    }
    /// Set a per-sheet extension property, retaining it on Markdown round trips.
    pub fn set_sheet_property(&mut self, si: u32, key: &str, value: &str) -> Result<(), String> {
        self.transact(|b| {
            let props = &mut b.meta_mut(si).unknown;
            if let Some(p) = props.iter_mut().find(|p| p.0 == key) {
                p.1 = value.to_owned();
            } else {
                props.push((key.to_owned(), value.to_owned()));
            }
            Ok(())
        })
    }
    pub fn set_note(&mut self, si: u32, r: i32, c: i32, text: String) -> Result<(), String> {
        self.transact(|b| {
            let notes = &mut b.meta_mut(si).features.notes;
            if text.is_empty() {
                notes.remove(&(r, c));
            } else {
                notes.entry((r, c)).or_default().text = text;
            }
            Ok(())
        })
    }
}

impl Rich {
    /// Text, inline style and reading for each span. OOXML phonetic offsets count UTF-16 units.
    pub fn spans(&self, plain: &str) -> Vec<(String, Run, Option<String>)> {
        let full: String = self.runs.iter().map(|r| r.text.as_str()).collect();
        let fallback = [Run {
            text: plain.into(),
            ..Default::default()
        }];
        let runs = if full == plain {
            self.runs.as_slice()
        } else {
            &fallback
        };
        let mut out: Vec<(String, Run, Option<String>)> = Vec::new();
        let mut pos = 0;
        let mut prior = None;
        for (ri, run) in runs.iter().enumerate() {
            for ch in run.text.chars() {
                let ruby = self
                    .ruby
                    .iter()
                    .position(|a| !self.hide_ruby && a.start <= pos && pos < a.end);
                if prior != Some((ri, ruby)) {
                    let reading = ruby.map(|i| {
                        if self.ruby[i].start == pos {
                            self.ruby[i].text.clone()
                        } else {
                            String::new()
                        }
                    });
                    out.push((String::new(), run.clone(), reading));
                    prior = Some((ri, ruby));
                }
                out.last_mut().unwrap().0.push(ch);
                pos += ch.len_utf16();
            }
        }
        out
    }
    pub fn html(&self, plain: &str) -> String {
        let esc = crate::html::escape;
        self.spans(plain)
            .into_iter()
            .map(|(text, run, ruby)| {
                let mut t = esc(&text);
                if run.bold {
                    t = format!("<b>{t}</b>");
                }
                if let Some(c) = run.color.as_deref().and_then(crate::style::normalize_color) {
                    t = format!("<span style=\"color:{c}\">{t}</span>");
                }
                t = match run.script.as_deref() {
                    Some("superscript") => format!("<sup>{t}</sup>"),
                    Some("subscript") => format!("<sub>{t}</sub>"),
                    _ => t,
                };
                if let Some(r) = ruby {
                    t = format!("<ruby>{t}<rt>{}</rt></ruby>", esc(&r));
                }
                t
            })
            .collect()
    }
}
impl Pattern {
    pub fn css(&self) -> String {
        let fg = crate::style::normalize_color(&self.fg).unwrap_or_else(|| "#000000".into());
        let bg = crate::style::normalize_color(&self.bg).unwrap_or_else(|| "#FFFFFF".into());
        let k = self.kind.as_str();
        let (angle, cross) = if k.contains("Horizontal") {
            ("0deg", false)
        } else if k.contains("Vertical") {
            ("90deg", false)
        } else if k.contains("Down") {
            ("45deg", false)
        } else if k.contains("Up") {
            ("135deg", false)
        } else {
            ("45deg", true)
        };
        let gap = if k.starts_with("dark") || k == "mediumGray" {
            3
        } else if k == "gray0625" {
            8
        } else {
            5
        };
        let stripe =
            |a| format!("repeating-linear-gradient({a},{fg} 0 1px,transparent 1px {gap}px)");
        let mut image = stripe(angle);
        if cross {
            image.push(',');
            image.push_str(&stripe("135deg"));
        }
        format!("background-color:{bg};background-image:{image};")
    }
}
